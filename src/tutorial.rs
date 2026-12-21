//! Learn from a tutorial video: the video plays behind the notes, scaled and moved so its keyboard
//! sits exactly on yours, and its falling notes land on your keys. ffmpeg decodes the pictures
//! (from any point, so jumps are exact) and the sound (all of it, up front, so it can be slowed
//! down and jumped around in instantly). The sound is the clock the pictures follow.

use crate::audio::Track;
use crate::scene::{is_black, Layout};
use crate::settings::VideoKeys;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, sync_channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

pub fn is_video(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "webm" | "mkv" | "avi" | "wmv" | "flv")
}

/// The video's title from its file name ("Song [id].mp4" from a link -> "Song").
pub fn title_of(path: &str) -> String {
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match stem.rfind(" [") {
        Some(i) if stem.ends_with(']') => stem[..i].to_string(),
        _ => stem,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub duration: f64,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub audio: bool,
}

impl Info {
    /// The size pictures are decoded at: at most 1280 wide, even numbers.
    pub fn decode_size(&self) -> (u32, u32) {
        let w = self.w.clamp(2, 1280) & !1;
        let h = ((self.h as f64 * w as f64 / self.w.max(1) as f64).round() as u32).max(2) & !1;
        (w, h)
    }
    pub fn aspect(&self) -> f32 {
        self.w as f32 / self.h.max(1) as f32
    }
}

fn ff(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin"]);
    crate::export::no_window(&mut c);
    c
}

/// Read a video's length, size, frame rate and whether it has sound (from ffmpeg's report).
pub fn probe(ffmpeg: &Path, file: &str) -> Result<Info, String> {
    let out = ff(ffmpeg).arg("-i").arg(file).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("couldn't run ffmpeg: {e}"))?;
    parse_probe(&String::from_utf8_lossy(&out.stderr))
}

fn parse_probe(text: &str) -> Result<Info, String> {
    let mut info = Info { duration: 0.0, w: 0, h: 0, fps: 30.0, audio: false };
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("Duration: ") {
            let d = rest.split(',').next().unwrap_or("");
            let p: Vec<f64> = d.split(':').filter_map(|x| x.trim().parse().ok()).collect();
            if p.len() == 3 {
                info.duration = p[0] * 3600.0 + p[1] * 60.0 + p[2];
            }
        }
        if l.starts_with("Stream #") && l.contains(": Video: ") && info.w == 0 {
            if l.contains("attached pic") {
                continue;
            }
            for part in l.split(',') {
                let t = part.trim();
                let first = t.split_whitespace().next().unwrap_or("");
                if let Some((a, b)) = first.split_once('x') {
                    if let (Ok(w), Ok(h)) = (a.parse::<u32>(), b.parse::<u32>()) {
                        if w >= 16 && h >= 16 && info.w == 0 {
                            info.w = w;
                            info.h = h;
                        }
                    }
                }
                if let Some(f) = t.strip_suffix(" fps") {
                    if let Ok(v) = f.trim().parse::<f64>() {
                        info.fps = v;
                    }
                }
            }
        }
        if l.starts_with("Stream #") && l.contains(": Audio: ") {
            info.audio = true;
        }
    }
    if info.w == 0 {
        return Err("no video in that file".into());
    }
    info.fps = info.fps.clamp(10.0, 60.0);
    Ok(info)
}

/// Pictures from `t0` on, decoded ahead a few frames at a time.
pub struct VideoStream {
    child: Child,
    rx: Receiver<Vec<u8>>,
    start: f64,
    fps: f64,
    /// frames taken so far
    n: u64,
    pending: Option<Vec<u8>>,
}

impl VideoStream {
    pub fn start(ffmpeg: &Path, file: &str, t0: f64, info: &Info) -> std::io::Result<Self> {
        let (w, h) = info.decode_size();
        let fps = info.fps;
        let mut cmd = ff(ffmpeg);
        cmd.args(["-loglevel", "error", "-ss", &format!("{:.3}", t0.max(0.0)), "-i"])
            .arg(file)
            .args(["-an", "-sn", "-vf", &format!("fps={fps},scale={w}:{h}:flags=bilinear"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        let mut out = child.stdout.take().expect("piped stdout");
        let (tx, rx) = sync_channel::<Vec<u8>>(3);
        let n = (w * h * 4) as usize;
        std::thread::Builder::new().name("tutorial-video".into()).spawn(move || loop {
            let mut buf = vec![0u8; n];
            if out.read_exact(&mut buf).is_err() || tx.send(buf).is_err() {
                return;
            }
        })?;
        Ok(Self { child, rx, start: t0.max(0.0), fps, n: 0, pending: None })
    }

    /// The newest picture due at time `t`, if a new one is due.
    pub fn frame_for(&mut self, t: f64) -> Option<Vec<u8>> {
        let mut best = None;
        loop {
            if self.pending.is_none() {
                match self.rx.try_recv() {
                    Ok(f) => self.pending = Some(f),
                    Err(_) => break,
                }
            }
            let ft = self.start + self.n as f64 / self.fps;
            if ft <= t + 0.5 / self.fps {
                best = self.pending.take();
                self.n += 1;
            } else {
                break;
            }
        }
        best
    }

    /// No picture has arrived yet (just started or jumped).
    pub fn waiting(&self) -> bool {
        self.n == 0
    }
}

impl Drop for VideoStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Decode all of the sound, as 16-bit stereo at `rate`, on a thread.
pub fn load_audio(ffmpeg: PathBuf, file: String, rate: u32) -> Receiver<Result<Vec<i16>, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = (|| {
            let mut c = ff(&ffmpeg);
            c.args(["-loglevel", "error", "-i"]).arg(&file).args(["-vn", "-sn", "-ac", "2", "-ar", &rate.to_string(), "-f", "s16le", "-"]);
            let out = c.stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|e| e.to_string())?;
            if out.stdout.is_empty() {
                return Err("no sound in that video".to_string());
            }
            Ok(out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
        })();
        let _ = tx.send(r);
    });
    rx
}

/// One picture at `t` (RGBA, decode size).
pub fn grab(ffmpeg: &Path, file: &str, t: f64, info: &Info) -> Option<Vec<u8>> {
    let (w, h) = info.decode_size();
    let out = ff(ffmpeg)
        .args(["-loglevel", "error", "-ss", &format!("{t:.3}"), "-i"])
        .arg(file)
        .args(["-frames:v", "1", "-an", "-vf", &format!("scale={w}:{h}"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.stdout.len() == (w * h * 4) as usize).then_some(out.stdout)
}

/// Look at a few pictures through the video and find its keyboard, on a thread.
pub fn detect_async(ffmpeg: PathBuf, file: String, info: Info) -> Receiver<Option<VideoKeys>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (w, h) = info.decode_size();
        let mut best: Option<(f32, VideoKeys)> = None;
        for f in [0.12, 0.3, 0.5, 0.7, 0.04] {
            let t = (info.duration * f).max(0.0);
            if let Some(img) = grab(&ffmpeg, &file, t, &info) {
                if let Some((score, k)) = detect_keys(&img, w as usize, h as usize) {
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, k));
                    }
                }
            }
            if best.is_some_and(|b| b.0 > 0.8) {
                break;
            }
        }
        let _ = tx.send(best.map(|b| b.1));
    });
    rx
}

/// Where a black key's middle sits, in white keys from the left edge of its octave's C.
fn black_u(pc: u8) -> f32 {
    match pc {
        1 => 1.0,
        3 => 2.0,
        6 => 4.0,
        8 => 5.0,
        _ => 6.0,
    }
}

/// How far a black key sits off the line between its two white keys, in white keys: on a
/// real keyboard C# and F# lean left, D# and A# right.
fn black_shift(pc: u8) -> f64 {
    match pc {
        1 => -0.1,
        3 => 0.1,
        6 => -0.15,
        10 => 0.15,
        _ => 0.0,
    }
}

const BLACK_PCS: [u8; 5] = [1, 3, 6, 8, 10];
const WHITE_PCS: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

/// Find a piano keyboard in a picture: the band of rows crossed by many short dark runs (the black
/// keys), the black keys' pattern of twos and threes (which tells C from F), and the white keys to
/// each side. Returns how sure it is (0..1) and where the keys are.
pub fn detect_keys(rgba: &[u8], w: usize, h: usize) -> Option<(f32, VideoKeys)> {
    let dbg = std::env::var("PV_DETECT_DEBUG").is_ok();
    macro_rules! fail {
        ($($a:tt)*) => {{
            if dbg {
                eprintln!($($a)*);
            }
            return None;
        }};
    }
    if w < 64 || h < 64 || rgba.len() < w * h * 4 {
        return None;
    }
    let lum = |x: usize, y: usize| -> u8 {
        let i = (y * w + x) * 4;
        ((rgba[i] as u32 * 54 + rgba[i + 1] as u32 * 183 + rgba[i + 2] as u32 * 19) >> 8) as u8
    };
    // dark runs between bright pixels, narrow enough to be black keys: their middles and widths
    // Dark runs between bright pixels, narrow enough to be black keys: their middles and widths.
    // Dark and bright are judged against the brightest pixel nearby, so a keyboard that is
    // washed out by a glow or see-through over a picture still shows its black keys.
    let runs = |y: usize| -> Vec<(f32, f32)> {
        let (min_w, max_w) = (w as f32 * 0.0025, w as f32 * 0.03);
        let row: Vec<i32> = (0..w).map(|x| lum(x, y) as i32).collect();
        // the white-key level nearby: the upper quartile of a window (a lit key or a glow line
        // can't raise it the way a maximum would), every 8 px
        let win = (w / 40).max(4);
        let step = 8;
        let levels: Vec<i32> = (0..w.div_ceil(step))
            .map(|i| {
                let x = i * step;
                let mut v: Vec<i32> = row[x.saturating_sub(win)..(x + win + 1).min(w)].to_vec();
                v.sort_unstable();
                v[v.len() * 3 / 4]
            })
            .collect();
        let near: Vec<i32> = (0..w).map(|x| levels[x / step]).collect();
        let bright = |x: usize| near[x] >= 35 && row[x] * 100 >= near[x] * 80;
        let dark = |x: usize| near[x] >= 35 && row[x] * 100 <= near[x] * 50;
        let darkish = |x: usize| row[x] * 100 <= near[x] * 68;
        let mut out = Vec::new();
        let mut x = 0;
        let mut seen_bright = false;
        while x < w {
            if bright(x) {
                seen_bright = true;
                x += 1;
            } else if dark(x) && seen_bright {
                let s = x;
                while x < w && darkish(x) {
                    x += 1;
                }
                let e = x;
                // soft (shaded) key edges: a few grey pixels before the white key
                let mut g = 0;
                while x < w && !bright(x) && g <= max_w as usize / 3 + 1 {
                    x += 1;
                    g += 1;
                }
                if x < w && bright(x) {
                    let rw = (e - s) as f32;
                    if rw >= min_w && rw <= max_w {
                        out.push((s as f32 + rw / 2.0, rw));
                    }
                }
            } else {
                x += 1;
            }
        }
        out
    };
    // the black-key band: from the bottom up, the tallest run of rows with many black keys
    let mut counts = vec![0usize; h];
    for (y, c) in counts.iter_mut().enumerate().skip(h * 2 / 5) {
        *c = runs(y).len();
    }
    let mut best_band: Option<(usize, usize)> = None;
    let mut y = h;
    while y > h * 2 / 5 {
        y -= 1;
        if counts[y] < 12 {
            continue;
        }
        let bottom = y;
        let c0 = counts[y] as i32;
        while y > h * 2 / 5 && counts[y - 1] >= 12 && (counts[y - 1] as i32 - c0).abs() <= 3 {
            y -= 1;
        }
        if best_band.is_none_or(|(t, b)| bottom - y > b - t) {
            best_band = Some((y, bottom));
        }
    }
    let Some((band_top, band_bot)) = best_band else { fail!("no band; counts {:?}", &counts[h * 2 / 5..]) };
    let band_h = band_bot - band_top + 1;
    if band_h < h / 40 {
        fail!("band too short {band_top}..{band_bot}");
    }
    // the row through the band where the most black keys show (lit keys and glare hide some)
    let mid = (band_top..=band_bot).max_by_key(|&y| (counts[y], usize::MAX - (y as i64 - (band_top + band_h / 2) as i64).unsigned_abs() as usize)).unwrap_or(band_top + band_h / 2);
    let keys = runs(mid);
    if keys.len() < 12 {
        fail!("few keys at {mid}");
    }
    let all: Vec<f32> = keys.iter().map(|k| k.0).collect();
    let gaps: Vec<f32> = all.windows(2).map(|p| p[1] - p[0]).collect();
    let mut sorted = gaps.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let small = sorted[sorted.len() / 5];
    // Which key is which, and how wide a white key is: try white-key widths around the narrow
    // gap, and for each, every way of calling one dark run a C#, D#, F#, G# or A#. Keep the one
    // where the most runs sit where black keys should and the fewest black keys go missing. Runs
    // that are really notes or glare, and keys hidden under lit notes, don't upset it.
    let u_of = |pc: u8| black_u(pc) as f64;
    let (x_min, x_max) = (all[0] as f64, all[all.len() - 1] as f64);
    let place = |ww: f64, c: f64, x: f64| -> (i32, u8, f64) {
        // the nearest black key to x: (octave, pitch class, distance in white keys)
        let d = (x - c) / ww;
        let oct = (d / 7.0).floor();
        let r = d - oct * 7.0;
        let mut best = (oct as i32, 1u8, f64::MAX);
        for pc in BLACK_PCS {
            for (o, uu) in [(0, u_of(pc)), (1, u_of(pc) + 7.0), (-1, u_of(pc) - 7.0)] {
                let e = (r - uu).abs();
                if e < best.2 {
                    best = (oct as i32 + o, pc, e);
                }
            }
        }
        best
    };
    let mut best: Option<(f64, f64, f64)> = None; // (score, ww, c)
    let steps = 120;
    for k in 0..=steps {
        let ww = small as f64 / 1.45 + (small as f64 * 1.1 - small as f64 / 1.45) * k as f64 / steps as f64;
        let per = 7.0 * ww;
        let mut tried: Vec<f64> = Vec::new();
        for &x in &all {
            for pc in BLACK_PCS {
                let c = (x as f64 - ww * u_of(pc)).rem_euclid(per);
                if tried.iter().any(|t| (t - c).abs() < 0.5) {
                    continue;
                }
                tried.push(c);
                let hits = all.iter().filter(|&&x2| place(ww, c, x2 as f64).2 < 0.22).count() as f64;
                // black keys that should show between the outermost runs but don't
                let mut expected = 0.0;
                let mut o = ((x_min - c) / per).floor() as i32;
                while c + per * o as f64 <= x_max {
                    for pc2 in BLACK_PCS {
                        let px = c + ww * (7.0 * o as f64 + u_of(pc2));
                        if px >= x_min - 1.0 && px <= x_max + 1.0 {
                            expected += 1.0;
                        }
                    }
                    o += 1;
                }
                let score = hits - 0.5 * (expected - hits).max(0.0);
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, ww, c));
                }
            }
        }
    }
    let (_, ww0, c0) = best?;
    // the runs that fit, named, then a least-squares fit through them for the exact size
    let mut named: Vec<(u8, i32)> = Vec::new();
    let mut xs: Vec<f32> = Vec::new();
    for &x in &all {
        let (o, pc, e) = place(ww0, c0, x as f64);
        if e < 0.22 && !named.contains(&(pc, o)) {
            named.push((pc, o));
            xs.push(x);
        }
    }
    if named.len() < 10 {
        fail!("only {} keys fit of {all:?}", named.len());
    }
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for (i, &(pc, oct)) in named.iter().enumerate() {
        let u = (7 * oct) as f64 + u_of(pc);
        let x = xs[i] as f64;
        sx += u;
        sy += x;
        sxx += u * u;
        sxy += u * x;
    }
    let n = named.len() as f64;
    let ww = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    let c = (sy - ww * sx) / n;
    let rel = named.iter().enumerate().map(|(i, &(pc, oct))| ((c + ww * ((7 * oct) as f64 + u_of(pc))) - xs[i] as f64).abs()).sum::<f64>() / n / ww.abs().max(1e-6);
    if !(ww > 2.0) || rel > 0.22 {
        fail!("no naming fits (residual {rel:.3} of a key) xs {xs:?}");
    }
    // the band found is where the black keys are darkest; their tops are often shaded lighter, so
    // follow the keys up for as long as they stay darker than the white keys beside them
    let mut band_top = band_top;
    let darker = |y: usize| -> f32 {
        let mut n = 0;
        for &x in &xs {
            let (l, r) = ((x as f64 - ww * 0.5).max(0.0) as usize, ((x as f64 + ww * 0.5) as usize).min(w - 1));
            let side = lum(l, y).max(lum(r, y)) as i32;
            if side >= 30 && (lum(x as usize, y) as i32) * 100 < side * 65 {
                n += 1;
            }
        }
        n as f32 / xs.len() as f32
    };
    while band_top > 0 && darker(band_top - 1) > 0.5 {
        band_top -= 1;
    }
    // the white keys run on past the outer black keys: find where the brightness ends
    let white_y = (band_bot + band_h / 3).min(h - 1);
    // how bright the white keys are there (keyboards can be drawn dark or tinted)
    let white_level = {
        let (a, b) = ((xs[0] as usize).min(w - 1), (xs[xs.len() - 1] as usize).min(w - 1));
        let mut v: Vec<u8> = (a..=b).map(|x| lum(x, white_y)).collect();
        v.sort_unstable();
        v[v.len() * 3 / 4] as i32
    };
    let row_bright = |x: f64| -> bool {
        let xi = x.round();
        xi >= 0.0 && (xi as usize) < w && white_level >= 25 && (lum(xi as usize, white_y) as i32) * 100 >= white_level * 55
    };
    let first_u = (7 * named[0].1) as f64 + black_u(named[0].0) as f64;
    let last_u = (7 * named[named.len() - 1].1) as f64 + black_u(named[named.len() - 1].0) as f64;
    // a black key sits on the edge `u` (whole white keys from C) and looks like one
    let black_ok = |u: f64| -> bool {
        let k = (u.round() as i64).rem_euclid(7);
        if k == 0 || k == 3 {
            return true; // B-C and E-F: no black key between
        }
        let x = c + ww * u;
        let (l, r) = (x - ww * 0.5, x + ww * 0.5);
        if l < 0.0 || r >= w as f64 {
            return false;
        }
        let side = lum(l as usize, mid).max(lum(r as usize, mid)) as i32;
        side >= 30 && (lum(x as usize, mid) as i32) * 100 < side * 60
    };
    // white edges sit at whole numbers of white keys from C; walk out a key at a time
    // (a black key or two hidden by a lit note is stepped over, as long as more follow)
    let walk = |from: f64, dir: f64| -> f64 {
        let (mut u, mut good, mut misses) = (from, from, 0);
        while (u - from).abs() < 60.0 {
            let next_mid = c + ww * (u + dir * 0.5);
            if !row_bright(next_mid) {
                break;
            }
            if black_ok(u) {
                misses = 0;
                u += dir;
                good = u;
            } else {
                misses += 1;
                if misses > 2 {
                    break;
                }
                u += dir;
            }
        }
        good
    };
    let mut lo_u = walk(first_u.floor(), -1.0);
    let mut hi_u = walk(last_u.ceil(), 1.0);
    // most tutorials show a whole 88-key piano (52 white keys): when nearly all of one is found
    // and the rest would fit in the picture, the last dim or hidden keys are there too
    if hi_u - lo_u >= 44.0 && hi_u - lo_u < 52.0 {
        let k = (lo_u.round() as i64).rem_euclid(7);
        if k == 5 && c + ww * (lo_u + 52.0) <= w as f64 * 1.01 {
            hi_u = lo_u + 52.0; // starts on an A: up to C8
        } else if (hi_u.round() as i64).rem_euclid(7) == 0 && c + ww * (hi_u - 52.0) >= -(w as f64) * 0.01 {
            lo_u = hi_u - 52.0; // ends after a C: down to A0
        }
    }
    // middle C: the C nearest a key and a half left of the middle of the keyboard
    let mid_u = (lo_u + hi_u) / 2.0 - 1.5;
    let mut c4_oct = (mid_u / 7.0).round() as i32;
    // but a long keyboard that starts on an A is an 88-key piano starting at A0 (even when its top
    // end is cut off by the picture's edge or something drawn over it)
    let lo_k = lo_u.round() as i32;
    if lo_k.rem_euclid(7) == 5 && (hi_u - lo_u >= 40.0 || c + ww * lo_u < w as f64 * 0.02) {
        c4_oct = lo_k.div_euclid(7) + 4;
    }
    let white_pitch = |u: f64| -> u8 {
        let k = u.round() as i32;
        let oct = k.div_euclid(7) - c4_oct;
        (60 + oct * 12 + WHITE_PCS[k.rem_euclid(7) as usize] as i32).clamp(0, 127) as u8
    };
    let lo = white_pitch(lo_u);
    let hi = white_pitch(hi_u - 1.0);
    let keys = VideoKeys {
        left: ((c + ww * lo_u) / w as f64) as f32,
        right: ((c + ww * hi_u) / w as f64) as f32,
        top: band_top as f32 / h as f32,
        lo,
        hi,
    };
    let score = (1.0 - rel as f32 * 3.0).clamp(0.0, 1.0) * (named.len() as f32 / 30.0).min(1.0);
    Some((score, keys))
}

/// Which of the video's keys are lit up right now. Each key is sampled where it is plain in the
/// video (white keys below the black ones, black keys near their back) and called lit when it is
/// much brighter or more colorful than it usually is (hands over the keys are neither). `base`
/// learns each key's usual (brightness, colorfulness).
pub fn lit_keys(rgba: &[u8], w: usize, h: usize, k: &VideoKeys, st: &mut LitState, lit: &mut [bool; 128]) {
    let base = &mut st.base;
    if rgba.len() < w * h * 4 || k.hi <= k.lo {
        return;
    }
    let whites: Vec<u8> = (k.lo..=k.hi).filter(|p| !is_black(*p)).collect();
    if whites.is_empty() {
        return;
    }
    let (x0, x1) = (k.left as f64 * w as f64, k.right as f64 * w as f64);
    let ww = (x1 - x0) / whites.len() as f64;
    let top = k.top as f64 * h as f64;
    let key_len = (h as f64 - top).min(5.5 * ww).max(2.0);
    let patch = |cx: f64, cy: f64| -> Option<(f32, f32)> {
        let r = (ww * 0.15).clamp(1.0, 4.0) as i64;
        let (mut sr, mut sg, mut sb, mut n) = (0u32, 0u32, 0u32, 0u32);
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (cx as i64 + dx, cy as i64 + dy);
                if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                    continue;
                }
                let i = (y as usize * w + x as usize) * 4;
                sr += rgba[i] as u32;
                sg += rgba[i + 1] as u32;
                sb += rgba[i + 2] as u32;
                n += 1;
            }
        }
        if n == 0 {
            return None;
        }
        let (r, g, b) = (sr as f32 / n as f32, sg as f32 / n as f32, sb as f32 / n as f32);
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        // brightness, and colorfulness (saturation, ignoring near-black). Skin tones (reddish
        // orange, the player's hands) don't count as color, so hands over keys don't light them.
        let skin = r >= g && g >= b && r - b > 20.0 && (g - b) < 0.75 * (r - b);
        let c = if mx < 60.0 || skin { 0.0 } else { (mx - mn) / mx };
        Some((mx / 255.0, c))
    };
    // Each key is watched at two spots, each against its own slowly learned look: a black
    // key on its upper body, a white key in the narrow strip between the black keys and on
    // its lower body. A key lights only when both spots change, so a hand resting on part of
    // a key (often tinted by the glow of the notes) doesn't count.
    let changed = |b: &[f32], v: f32, c: f32| -> (bool, bool) {
        let (dv, dc) = (v - b[0], c - b[1]);
        (dv > 0.3 || (dc > 0.25 && dv > -0.45), dv < 0.15 && dc < 0.12)
    };
    let mut seen = [[f32::NAN; 6]; 128];
    for p in k.lo..=k.hi {
        let spots = if is_black(p) {
            let wi = whites.iter().position(|&q| q == p + 1).unwrap_or(0) as f64;
            let cx = x0 + (wi + black_shift(p % 12)) * ww;
            [(cx, top + 0.2 * key_len), (cx, top + 0.4 * key_len), (cx, top + 0.55 * key_len)]
        } else {
            let wi = whites.iter().position(|&q| q == p).unwrap_or(0) as f64;
            let cx = x0 + (wi + 0.5) * ww;
            [(cx, top + 0.25 * key_len), (cx, top + 0.7 * key_len), (cx, (top + 0.92 * key_len).min(h as f64 - 2.0))]
        };
        if let (Some(s0), Some(s1), Some(s2)) = (patch(spots[0].0, spots[0].1), patch(spots[1].0, spots[1].1), patch(spots[2].0, spots[2].1)) {
            seen[p as usize] = [s0.0, s0.1, s1.0, s1.1, s2.0, s2.1];
        }
    }
    // A key's first look: the middle look of its nearby keys of the same color (most keys
    // are up at any moment), so a key already lit when the video starts or jumps still counts.
    for p in k.lo..=k.hi {
        if base[p as usize][0] >= 0.0 || seen[p as usize][0].is_nan() {
            continue;
        }
        let near: Vec<usize> = (k.lo..=k.hi)
            .filter(|&q| is_black(q) == is_black(p) && (q as i32 - p as i32).abs() <= 9 && !seen[q as usize][0].is_nan())
            .map(|q| q as usize)
            .collect();
        for j in 0..6 {
            let mut vals: Vec<f32> = near.iter().map(|&q| seen[q][j]).collect();
            vals.sort_by(|a, b| a.total_cmp(b));
            base[p as usize][j] = vals[vals.len() / 2];
        }
    }
    // How much of a key's width has changed, across its lower body: the glow of a lit key
    // often spills onto its neighbor, and a lit key should be mostly covered.
    let cover = |p: u8, b: &[f32]| -> f32 {
        let (cx, cy, half) = if is_black(p) {
            let wi = whites.iter().position(|&q| q == p + 1).unwrap_or(0) as f64;
            (x0 + (wi + black_shift(p % 12)) * ww, top + 0.4 * key_len, 0.18 * ww)
        } else {
            let wi = whites.iter().position(|&q| q == p).unwrap_or(0) as f64;
            (x0 + (wi + 0.5) * ww, top + 0.7 * key_len, 0.38 * ww)
        };
        let n = 5;
        let hits = (0..n)
            .filter(|&j| {
                let x = cx - half + 2.0 * half * j as f64 / (n - 1) as f64;
                patch(x, cy).is_some_and(|(v, c)| changed(b, v, c).0)
            })
            .count();
        hits as f32 / n as f32
    };
    // The falling notes, just above the keys: how much brighter each key's column is there
    // than the columns around it. A note sits squarely over the key it plays, while the
    // light of a lit key (often a real keyboard, lit from below) bleeds onto its neighbors.
    let (band0, band1) = ((top - 0.35 * ww).max(0.0) as usize, (top - 0.08 * ww).max(1.0) as usize);
    let mut col = [f32::NAN; 128];
    if band1 > band0 {
        for p in k.lo..=k.hi {
            let (cx, half) = if is_black(p) {
                let wi = whites.iter().position(|&q| q == p + 1).unwrap_or(0) as f64;
                (x0 + (wi + black_shift(p % 12)) * ww, 0.12 * ww)
            } else {
                let wi = whites.iter().position(|&q| q == p).unwrap_or(0) as f64;
                (x0 + (wi + 0.5) * ww, 0.25 * ww)
            };
            let (xa, xb) = ((cx - half).max(0.0) as usize, ((cx + half) as usize + 1).min(w));
            let (mut sum, mut n) = (0u32, 0u32);
            for y in band0..band1.min(h) {
                for x in xa..xb {
                    let i = (y * w + x) * 4;
                    sum += rgba[i].max(rgba[i + 1]).max(rgba[i + 2]) as u32;
                    n += 1;
                }
            }
            if n > 0 {
                col[p as usize] = sum as f32 / n as f32 / 255.0;
            }
        }
    }
    let window = (0.3 * st.fps).round().max(2.0) as u32;
    for p in k.lo..=k.hi {
        let i = p as usize;
        if col[i].is_nan() {
            continue;
        }
        let mut near: Vec<f32> = (k.lo.max(p.saturating_sub(9))..=k.hi.min(p + 9)).filter(|&q| q != p && !col[q as usize].is_nan()).map(|q| col[q as usize]).collect();
        if near.is_empty() {
            continue;
        }
        near.sort_by(|a, b| a.total_cmp(b));
        let score = col[i] - near[near.len() / 2];
        st.note[i] = if score > 0.05 { score.max(if st.since[i] <= window { st.note[i] } else { 0.0 }) } else if st.since[i] <= window { st.note[i] } else { 0.0 };
        st.since[i] = if score > 0.05 { 0 } else { st.since[i].saturating_add(1) };
    }
    let since = st.since;
    // How the keys around each one look right now (most keys are up at any moment): a lit
    // key must also stand out from them, so a fade or a change of lighting over the whole
    // keyboard doesn't light keys, or leave them lit.
    let mut near_look = [[f32::NAN; 6]; 128];
    for p in k.lo..=k.hi {
        let near: Vec<usize> = (k.lo..=k.hi)
            .filter(|&q| q != p && is_black(q) == is_black(p) && (q as i32 - p as i32).abs() <= 9 && !seen[q as usize][0].is_nan())
            .map(|q| q as usize)
            .collect();
        if near.is_empty() {
            continue;
        }
        for j in 0..6 {
            let mut vals: Vec<f32> = near.iter().map(|&q| seen[q][j]).collect();
            vals.sort_by(|a, b| a.total_cmp(b));
            near_look[p as usize][j] = vals[vals.len() / 2];
        }
    }
    // a key's spot changed: since its own unlit look, and against the keys around it
    let spot = |b: &[f32; 6], i: usize, j: usize| -> (bool, bool) {
        let s = seen[i];
        let (on, off) = changed(&b[j..j + 2], s[j], s[j + 1]);
        if near_look[i][0].is_nan() {
            return (on, off);
        }
        let (non, noff) = changed(&near_look[i][j..j + 2], s[j], s[j + 1]);
        (on && non, off || noff)
    };
    // whether each key's look changed at either spot this frame
    let mut moved = [false; 128];
    for p in k.lo..=k.hi {
        let i = p as usize;
        let s = seen[i];
        if s[0].is_nan() || base[i][0] < 0.0 {
            continue;
        }
        moved[i] = spot(&base[i], i, 0).0 || spot(&base[i], i, 2).0;
    }
    let white_beside = |p: u8, up: bool| -> Option<usize> {
        let mut q = p;
        loop {
            q = if up { q.checked_add(1)? } else { q.checked_sub(1)? };
            if q < k.lo || q > k.hi {
                return None;
            }
            if !is_black(q) {
                return Some(q as usize);
            }
        }
    };
    let noted = |i: usize| since[i] <= window;
    // Once a video has shown that its notes fall onto the keys it lights, a white key lights
    // only under a note (black keys' narrow columns sit too close to the white notes beside
    // them to tell).
    let by_notes = st.agree > 0.55 && st.samples >= 12;
    let mut strength = [0.0f32; 128];
    let mut bottom = [0.0f32; 128];
    for p in k.lo..=k.hi {
        let i = p as usize;
        let s = seen[i];
        if s[0].is_nan() || base[i][0] < 0.0 {
            continue;
        }
        let (on0, off0) = spot(&base[i], i, 0);
        let (on1, off1) = spot(&base[i], i, 2);
        let b = &mut base[i];
        let white_by_notes = by_notes && !is_black(p);
        let beside = [white_beside(p, false), white_beside(p, true)].into_iter().flatten().any(|j| moved[j]);
        if lit[i] {
            // with notes to go by, a key stays lit while it (or, under a note, the key beside
            // it) stays lit in the video; it goes out after a few frames without, so a flicker
            // in the video's light doesn't play the note again
            let out = if white_by_notes { off0 && off1 && !(noted(i) && beside) } else { off0 || off1 };
            if out {
                st.offrun[i] = st.offrun[i].saturating_add(1);
                if st.offrun[i] as f64 >= (0.06 * st.fps).max(2.0) {
                    lit[i] = false;
                }
            } else {
                st.offrun[i] = 0;
            }
        } else if white_by_notes {
            // under a note, the key needs to light (near the notes and lower down, or either
            // one when the note is clear: the light of a real keyboard spreads unevenly)
            // (or, under a clear note, when the key beside it lit instead: the camera's view
            // and the light of a real keyboard can put the glow a little off the note)
            if noted(i) && ((on0 && on1) || ((on0 || on1) && st.note[i] > 0.08) || (beside && st.note[i] > 0.12)) {
                lit[i] = true;
                st.offrun[i] = 0;
            }
        } else if on0 && on1 && cover(p, &b[2..4]) >= 0.6 {
            lit[i] = true;
            st.offrun[i] = 0;
            // a clear, lone white key: did a note fall onto it? (that tells whether this video
            // has notes to go by)
            let touching = (p > k.lo && lit[i - 1]) || (p < k.hi && i + 1 < 128 && lit[i + 1]);
            if !is_black(p) && !touching && cover(p, &b[2..4]) >= 0.8 {
                let hit = if noted(i) { 1.0 } else { 0.0 };
                st.agree += (hit - st.agree) * 0.1;
                st.samples = st.samples.saturating_add(1);
            }
        }
        if !lit[i] && !(white_by_notes && noted(i)) {
            // follow slow changes in the picture
            for j in 0..6 {
                b[j] += (s[j] - b[j]) * 0.05;
            }
        }
        if lit[i] {
            // mostly how much brighter it got (color alone jumps in dark, tinted pictures)
            let rise = (s[0] - b[0]).max(0.0) + (s[2] - b[2]).max(0.0) + 0.25 * ((s[1] - b[1]).abs() + (s[3] - b[3]).abs());
            strength[i] = cover(p, &b[2..4]) * rise;
            // and at the key's far end, where the glow of a lit neighbor (strongest where the
            // note meets the keys) has faded
            bottom[i] = (s[4] - b[4]).max((s[5] - b[5]).abs());
        }
    }
    // the clearest note seen over each key while it's been lit
    for p in k.lo..=k.hi {
        let i = p as usize;
        st.peak[i] = if lit[i] { st.peak[i].max(st.note[i]) } else { 0.0 };
    }
    // Two touching keys both lit, one clearly weaker: that's one note's glow spilling onto
    // its neighbor, so only the key the note sits on stays lit. Touching keys are a black key
    // and the white keys beside it, and two white keys with no black key between them (E and
    // F, B and C). The weaker one has changed much less at its far end, or (two white keys)
    // across its body.
    for p in k.lo..k.hi {
        let q = p + 1;
        let (i, j) = (p as usize, q as usize);
        if !lit[i] || !lit[j] {
            continue;
        }
        let both_white = !is_black(p) && !is_black(q);
        let weaker = |a: usize, b: usize| {
            if both_white && by_notes {
                // the falling notes tell: one under a note, the other not as clearly
                return (st.note[b] > 0.1 && st.note[a] < 0.5 * st.note[b]) || st.peak[a] < 0.5 * st.peak[b];
            }
            bottom[a] < 0.5 * bottom[b] || (both_white && strength[a] < 0.75 * strength[b])
        };
        if weaker(i, j) {
            lit[i] = false;
        } else if weaker(j, i) {
            lit[j] = false;
        }
    }
}

/// What `lit_keys` learns about a video as it plays: each key's unlit look, the falling
/// notes over each key, and whether the video's notes can be gone by.
pub struct LitState {
    base: [[f32; 6]; 128],
    /// how clearly a note showed over each key lately, and frames since one did
    note: [f32; 128],
    since: [u32; 128],
    /// the clearest note over each key since it lit
    peak: [f32; 128],
    /// frames in a row a lit key has looked out
    offrun: [u8; 128],
    /// how often a clearly lit key had a note fall onto it (and out of how many)
    agree: f32,
    samples: u32,
    fps: f64,
}

impl LitState {
    pub fn new(fps: f64) -> Self {
        Self { base: [[-1.0; 6]; 128], note: [0.0; 128], since: [u32::MAX; 128], peak: [0.0; 128], offrun: [0; 128], agree: 0.0, samples: 0, fps: fps.max(1.0) }
    }

    /// After a jump: relearn the keys' look, but keep what's known about the notes.
    pub fn jumped(&mut self) {
        self.base = [[-1.0; 6]; 128];
        self.note = [0.0; 128];
        self.since = [u32::MAX; 128];
    }
}

/// x of a white key's left edge on the screen keyboard (also past either end of it).
fn white_left(lay: &Layout, first_key: u8, p: u8) -> f32 {
    let first_white = (first_key..=127).find(|&k| !is_black(k)).unwrap_or(first_key);
    let ww = lay.key_w[first_white as usize].max(1.0);
    let wi = |k: u8| -> i32 { (0..k).filter(|&q| !is_black(q)).count() as i32 };
    lay.key_x[first_white as usize] + (wi(p) - wi(first_white)) as f32 * ww
}

/// The lowest white key at or above `p`.
pub fn white_at_or_above(p: u8) -> u8 {
    if is_black(p) { p + 1 } else { p }
}

/// How to draw the video so its keys sit on the screen keyboard: the screen-to-video mapping
/// (video uv = screen uv * scale + offset).
pub fn lined_up(k: &VideoKeys, aspect: f32, lay: &Layout, first_key: u8) -> ([f32; 2], [f32; 2]) {
    let x0 = white_left(lay, first_key, k.lo);
    // the right edge of `hi` is the left edge of the next white key
    let x1 = white_left(lay, first_key, white_at_or_above(k.hi.saturating_add(1).min(127)));
    let x1 = if x1 <= x0 { x0 + 1.0 } else { x1 };
    let span = (k.right - k.left).max(0.01);
    let dw = (x1 - x0) / span; // video width on screen
    let dh = dw / aspect.max(0.1);
    let ox = x0 - k.left * dw;
    let oy = lay.edge - k.top * dh;
    ([lay.w / dw, lay.h / dh], [-ox / dw, -oy / dh])
}

/// The whole video fitted into the screen above the keyboard (while lining up by hand), and the
/// rectangle (px) it fills.
pub fn fitted(aspect: f32, lay: &Layout) -> (([f32; 2], [f32; 2]), [f32; 4]) {
    // room above for the instructions card, below for the play bar
    let (top, bottom) = ((lay.edge * 0.1).max(80.0), (lay.edge * 0.15).max(100.0));
    let (aw, ah) = (lay.w * 0.92, (lay.edge - top - bottom).max(10.0));
    let (dw, dh) = if aw / ah > aspect { (ah * aspect, ah) } else { (aw, aw / aspect) };
    let ox = (lay.w - dw) / 2.0;
    let oy = top + (ah - dh) / 2.0;
    (([lay.w / dw, lay.h / dh], [-ox / dw, -oy / dh]), [ox, oy, dw, dh])
}

/// An open tutorial video: its pictures, its sound and the play position.
pub struct Tutorial {
    pub path: String,
    pub info: Info,
    ffmpeg: PathBuf,
    video: Option<VideoStream>,
    pub track: Option<Arc<Track>>,
    audio_rx: Option<Receiver<Result<Vec<i16>, String>>>,
    pub detect_rx: Option<Receiver<Option<VideoKeys>>>,
    pub playing: bool,
    pub speed: f64,
    /// play position (s), when no sound drives it
    pos: f64,
    /// last position the sound reported and when it was read, to move smoothly between reports
    audio_seen: (f64, Instant),
    /// a jump asked for while the last one is still starting up (dragging the bar)
    pending_seek: Option<f64>,
    last_restart: Instant,
    /// a picture has been shown
    pub shown: bool,
    /// lining up the keyboard by hand
    pub calibrating: bool,
    pub audio_failed: bool,
}

impl Tutorial {
    pub fn open(ffmpeg: &Path, path: &str, rate: u32, start: f64) -> Result<Self, String> {
        let info = probe(ffmpeg, path)?;
        let audio_rx = info.audio.then(|| load_audio(ffmpeg.to_path_buf(), path.to_string(), rate));
        let start = if start > 0.0 && start < info.duration - 1.0 { start } else { 0.0 };
        let video = VideoStream::start(ffmpeg, path, start, &info).map_err(|e| e.to_string())?;
        Ok(Self {
            path: path.to_string(),
            info,
            ffmpeg: ffmpeg.to_path_buf(),
            video: Some(video),
            track: None,
            audio_rx,
            detect_rx: None,
            playing: false,
            speed: 1.0,
            pos: start,
            audio_seen: (start, Instant::now()),
            pending_seek: None,
            last_restart: Instant::now(),
            shown: false,
            calibrating: false,
            audio_failed: false,
        })
    }

    pub fn detect(&mut self) {
        self.detect_rx = Some(detect_async(self.ffmpeg.clone(), self.path.clone(), self.info.clone()));
    }

    /// The sound finished decoding: returns it once, to hand to the audio engine.
    pub fn poll_audio(&mut self, rate: u32) -> Option<Arc<Track>> {
        let r = self.audio_rx.as_ref()?.try_recv().ok()?;
        self.audio_rx = None;
        match r {
            Ok(samples) => {
                let t = Arc::new(Track::new(samples, rate));
                t.ctl.seek(self.pos);
                t.ctl.set_speed(self.speed as f32);
                t.ctl.playing.store(self.playing, std::sync::atomic::Ordering::Relaxed);
                self.track = Some(t.clone());
                Some(t)
            }
            Err(e) => {
                crate::log!("Tutorial sound: {e}");
                self.audio_failed = true;
                None
            }
        }
    }

    pub fn loading_sound(&self) -> bool {
        self.audio_rx.is_some()
    }

    fn sound_clock(&self, audio_running: bool) -> Option<&Track> {
        self.track.as_deref().filter(|t| audio_running && t.ctl.alive.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Where the video is now (s).
    pub fn pos(&self) -> f64 {
        self.pos
    }

    pub fn duration(&self) -> f64 {
        self.info.duration
    }

    /// Move the clock on; returns the picture to show, if a new one is due.
    pub fn tick(&mut self, audio_running: bool) -> Option<Vec<u8>> {
        if let Some(t) = self.pending_seek {
            if self.last_restart.elapsed().as_secs_f64() > 0.12 {
                self.pending_seek = None;
                self.restart_video(t);
                self.audio_seen = (self.pos, Instant::now());
            }
        }
        let clock = self.sound_clock(audio_running).map(|t| t.ctl.pos());
        if self.playing && self.pending_seek.is_none() {
            match clock {
                Some(a) => {
                    // the sound reports in steps (one per audio buffer): glide between them
                    if (a - self.audio_seen.0).abs() > 1e-9 {
                        self.audio_seen = (a, Instant::now());
                    }
                    let ahead = (self.audio_seen.1.elapsed().as_secs_f64() * self.speed).min(0.08);
                    self.pos = self.audio_seen.0 + ahead;
                }
                // no sound to follow: the wall clock (frame times can be uneven or capped)
                None => self.pos = self.audio_seen.0 + self.audio_seen.1.elapsed().as_secs_f64() * self.speed,
            }
            if self.pos >= self.info.duration {
                self.pos = self.info.duration;
                self.set_playing(false);
            }
        }
        let f = self.video.as_mut()?.frame_for(self.pos);
        if f.is_some() {
            self.shown = true;
        }
        f
    }

    pub fn set_playing(&mut self, on: bool) {
        if on && self.pos >= self.info.duration - 0.05 {
            self.seek(0.0, true);
        }
        self.playing = on;
        if let Some(t) = &self.track {
            if on {
                t.ctl.seek(self.pos);
            }
            t.ctl.playing.store(on, std::sync::atomic::Ordering::Relaxed);
        }
        self.audio_seen = (self.pos, Instant::now());
    }

    pub fn set_speed(&mut self, v: f64) {
        self.speed = v.clamp(0.25, 2.0);
        self.audio_seen = (self.pos, Instant::now());
        if let Some(t) = &self.track {
            t.ctl.set_speed(self.speed as f32);
        }
    }

    pub fn set_volume(&self, v: f32) {
        if let Some(t) = &self.track {
            t.ctl.set_volume(v);
        }
    }

    /// Jump to `t`. `now` = start the pictures there right away (else at most every 120 ms, for
    /// dragging along the bar).
    pub fn seek(&mut self, t: f64, now: bool) {
        let t = t.clamp(0.0, (self.info.duration - 0.02).max(0.0));
        self.pos = t;
        self.audio_seen = (t, Instant::now());
        if let Some(tr) = &self.track {
            tr.ctl.seek(t);
        }
        if now || self.last_restart.elapsed().as_secs_f64() > 0.12 {
            self.pending_seek = None;
            self.restart_video(t);
        } else {
            self.pending_seek = Some(t);
        }
    }

    fn restart_video(&mut self, t: f64) {
        self.video = None; // stop the old decoder first
        self.last_restart = Instant::now();
        match VideoStream::start(&self.ffmpeg, &self.path, t, &self.info) {
            Ok(v) => self.video = Some(v),
            Err(e) => crate::log!("Tutorial video: {e}"),
        }
    }

    /// A jump is still waiting for its first picture.
    pub fn busy(&self) -> bool {
        self.pending_seek.is_some() || self.video.as_ref().is_some_and(|v| v.waiting())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_text() {
        let t = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'x.mp4':\n  Duration: 00:03:21.45, start: 0.000000, bitrate: 1500 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080 [SAR 1:1 DAR 16:9], 1300 kb/s, 59.94 fps, 59.94 tbr, 60k tbn (default)\n  Stream #0:1[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 128 kb/s (default)\n";
        let i = parse_probe(t).unwrap();
        assert_eq!((i.w, i.h), (1920, 1080));
        assert!((i.duration - 201.45).abs() < 1e-6);
        assert!((i.fps - 59.94).abs() < 1e-6);
        assert!(i.audio);
        assert_eq!(i.decode_size(), (1280, 720));
        assert!(parse_probe("Duration: 00:00:01.00").is_err());
    }

    #[test]
    fn titles() {
        assert_eq!(title_of("C:/x/River Flows in You - Piano Tutorial [abc123XYZ].mp4"), "River Flows in You - Piano Tutorial");
        assert_eq!(title_of("song.mkv"), "song");
    }

    /// Draw a keyboard from `lo` to `hi` (white keys) into a dark picture, Synthesia style.
    fn draw_keyboard(w: usize, h: usize, x0: f32, x1: f32, top: usize, lo: u8, hi: u8) -> Vec<u8> {
        let mut img = vec![0u8; w * h * 4];
        for px in img.chunks_exact_mut(4) {
            px.copy_from_slice(&[18, 20, 30, 255]);
        }
        let whites: Vec<u8> = (lo..=hi).filter(|p| !is_black(*p)).collect();
        let ww = (x1 - x0) / whites.len() as f32;
        let mut set = |x: usize, y: usize, c: [u8; 3]| {
            if x < w && y < h {
                let i = (y * w + x) * 4;
                img[i..i + 3].copy_from_slice(&c);
            }
        };
        let bot = h;
        for (i, _) in whites.iter().enumerate() {
            let a = x0 + i as f32 * ww;
            for x in a.ceil() as usize..(a + ww).floor() as usize {
                let edge = (x as f32 - a) < 1.0;
                for y in top..bot {
                    set(x, y, if edge { [70, 70, 70] } else { [235, 235, 235] });
                }
            }
        }
        let bh = ((bot - top) as f32 * 0.62) as usize;
        for (i, &p) in whites.iter().enumerate() {
            let b = p + 1;
            if b <= hi && is_black(b) {
                let cx = x0 + (i + 1) as f32 * ww;
                let bw = ww * 0.58;
                for x in (cx - bw / 2.0) as usize..(cx + bw / 2.0) as usize {
                    for y in top..top + bh {
                        set(x, y, [15, 15, 15]);
                    }
                }
            }
        }
        // a falling note, to make it harder
        for x in 300..330 {
            for y in 100..top {
                set(x, y, [80, 200, 255]);
            }
        }
        img
    }

    #[test]
    fn finds_an_88_key_keyboard() {
        let (w, h) = (1280, 720);
        let img = draw_keyboard(w, h, 0.0, 1280.0, 600, 21, 108);
        let (score, k) = detect_keys(&img, w, h).expect("found");
        assert_eq!((k.lo, k.hi), (21, 108), "{k:?}");
        assert!((k.left - 0.0).abs() < 0.01 && (k.right - 1.0).abs() < 0.01, "{k:?}");
        assert!((k.top - 600.0 / 720.0).abs() < 0.01, "{k:?}");
        assert!(score > 0.5, "{score}");
    }

    #[test]
    fn finds_a_61_key_keyboard_with_margins() {
        let (w, h) = (1280, 720);
        let img = draw_keyboard(w, h, 90.0, 1190.0, 560, 36, 96);
        let (_, k) = detect_keys(&img, w, h).expect("found");
        assert_eq!((k.lo, k.hi), (36, 96), "{k:?}");
        assert!((k.left - 90.0 / 1280.0).abs() < 0.01 && (k.right - 1190.0 / 1280.0).abs() < 0.01, "{k:?}");
    }

    #[test]
    fn sees_lit_keys() {
        let (w, h) = (1280, 720);
        let mut img = draw_keyboard(w, h, 0.0, 1280.0, 600, 21, 108);
        let k = VideoKeys { left: 0.0, right: 1.0, top: 600.0 / 720.0, lo: 21, hi: 108 };
        let (mut base, mut lit) = (super::LitState::new(30.0), [false; 128]);
        lit_keys(&img, w, h, &k, &mut base, &mut lit);
        assert!(lit.iter().all(|l| !l));
        // light middle C (white, index 23) and C#4 (black) in blue
        let ww = 1280.0 / 52.0;
        let mut paint = |x0: f32, x1: f32, y0: usize, y1: usize| {
            for y in y0..y1 {
                for x in x0 as usize..x1 as usize {
                    let i = (y * w + x) * 4;
                    img[i..i + 3].copy_from_slice(&[60, 140, 255]);
                }
            }
        };
        paint(23.0 * ww + 2.0, 24.0 * ww - 8.0, 600, 720);
        paint(24.0 * ww - 5.0, 24.0 * ww + 5.0, 600, 672);
        lit_keys(&img, w, h, &k, &mut base, &mut lit);
        let on: Vec<usize> = (0..128).filter(|&i| lit[i]).collect();
        assert_eq!(on, vec![60, 61]);
    }

    #[test]
    fn a_glow_over_two_keys_lights_the_one_it_mostly_covers() {
        let (w, h) = (1280, 720);
        let mut img = draw_keyboard(w, h, 0.0, 1280.0, 600, 21, 108);
        let k = VideoKeys { left: 0.0, right: 1.0, top: 600.0 / 720.0, lo: 21, hi: 108 };
        let (mut base, mut lit) = (super::LitState::new(30.0), [false; 128]);
        lit_keys(&img, w, h, &k, &mut base, &mut lit);
        // E4 is white index 25 and F4 26 (no black key between them): a purple column over
        // all of E4 and over half of F4, as a note's glow spills onto its neighbor
        let ww = 1280.0f32 / 52.0;
        for y in 600..720 {
            for x in (25.0 * ww) as usize..(26.55 * ww) as usize {
                let i = (y * w + x) * 4;
                if img[i] > 128 {
                    // the black keys stay as they are
                    img[i..i + 3].copy_from_slice(&[170, 120, 255]);
                }
            }
        }
        lit_keys(&img, w, h, &k, &mut base, &mut lit);
        let on: Vec<usize> = (0..128).filter(|&i| lit[i]).collect();
        assert_eq!(on, vec![64]);
    }

    #[test]
    fn a_glow_onto_the_black_key_beside_doesnt_light_it() {
        let (w, h) = (1280, 720);
        let mut img = draw_keyboard(w, h, 0.0, 1280.0, 600, 21, 108);
        let k = VideoKeys { left: 0.0, right: 1.0, top: 600.0 / 720.0, lo: 21, hi: 108 };
        let (mut base, mut lit) = (super::LitState::new(30.0), [false; 128]);
        lit_keys(&img, w, h, &k, &mut base, &mut lit);
        // G4 (white index 27) lit purple all the way down; its glow tints most of
        // F#4, the black key on its left edge
        let ww = 1280.0f32 / 52.0;
        for y in 600..720 {
            for x in (27.0 * ww) as usize..(28.0 * ww) as usize {
                let i = (y * w + x) * 4;
                if img[i] > 128 {
                    img[i..i + 3].copy_from_slice(&[170, 120, 255]);
                }
            }
        }
        for y in 600..660 {
            for x in (26.6 * ww) as usize..(27.4 * ww) as usize {
                let i = (y * w + x) * 4;
                if img[i] < 128 {
                    img[i..i + 3].copy_from_slice(&[150, 110, 230]);
                }
            }
        }
        lit_keys(&img, w, h, &k, &mut base, &mut lit);
        let on: Vec<usize> = (0..128).filter(|&i| lit[i]).collect();
        assert_eq!(on, vec![67]);
    }

    #[test]
    fn nothing_in_a_plain_picture() {
        let img = vec![40u8; 640 * 360 * 4];
        assert!(detect_keys(&img, 640, 360).is_none());
    }

    #[test]
    fn lines_up_with_the_screen_keys() {
        let mut s = crate::settings::Settings::default();
        s.layout.first_key = 21;
        s.layout.last_key = 108;
        let lay = Layout::new(&s, 1920.0, 1080.0);
        let k = VideoKeys { left: 0.05, right: 0.95, top: 0.8, lo: 21, hi: 108 };
        let (sc, off) = lined_up(&k, 16.0 / 9.0, &lay, 21);
        // the screen's left edge shows the video's left key edge, and the keyboard edge its key tops
        let u0 = 0.0 * sc[0] + off[0];
        let u1 = 1.0 * sc[0] + off[0];
        assert!((u0 - 0.05).abs() < 1e-3 && (u1 - 0.95).abs() < 1e-3, "{u0} {u1}");
        let v = (lay.edge / lay.h) * sc[1] + off[1];
        assert!((v - 0.8).abs() < 1e-3, "{v}");
    }
}

#[cfg(test)]
mod real_videos {
    /// PV_DETECT=video.mp4 cargo test detect_in_a_real_video -- --ignored --nocapture
    #[test]
    #[ignore]
    fn detect_in_a_real_video() {
        let Ok(f) = std::env::var("PV_DETECT") else { return };
        let ff = std::path::Path::new("ffmpeg");
        let info = super::probe(ff, &f).unwrap();
        println!("{info:?}");
        let (w, h) = info.decode_size();
        for frac in [0.04, 0.12, 0.3, 0.5, 0.7] {
            let t = info.duration * frac;
            let img = super::grab(ff, &f, t, &info).unwrap();
            println!("t={t:.1}: {:?}", super::detect_keys(&img, w as usize, h as usize));
        }
    }
}

#[cfg(test)]
mod clock_check {
    /// PV_DETECT=video.mp4 cargo test clock_follows_the_wall -- --ignored --nocapture
    #[test]
    #[ignore]
    fn clock_follows_the_wall() {
        let Ok(f) = std::env::var("PV_DETECT") else { return };
        let mut t = super::Tutorial::open(std::path::Path::new("ffmpeg"), &f, 48000, 0.0).unwrap();
        t.set_playing(true);
        let start = std::time::Instant::now();
        let mut frames = 0;
        while start.elapsed().as_secs_f64() < 3.0 {
            if t.tick(false).is_some() {
                frames += 1;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        println!("pos {:.3} after {:.3}s, {frames} frames", t.pos(), start.elapsed().as_secs_f64());
    }
}

#[cfg(test)]
mod lit_check {
    /// PV_DETECT=video.mp4 PV_AT=52 cargo test lit_in_a_real_video -- --ignored --nocapture
    #[test]
    #[ignore]
    fn lit_in_a_real_video() {
        let Ok(f) = std::env::var("PV_DETECT") else { return };
        let at: f64 = std::env::var("PV_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(30.0);
        let ff = std::path::Path::new("ffmpeg");
        let info = super::probe(ff, &f).unwrap();
        let (w, h) = info.decode_size();
        let k = super::detect_keys(&super::grab(ff, &f, at, &info).unwrap(), w as usize, h as usize).unwrap().1;
        let mut v = super::VideoStream::start(ff, &f, at, &info).unwrap();
        let (mut base, mut lit) = (super::LitState::new(info.fps), [false; 128]);
        let frames: usize = std::env::var("PV_N").ok().and_then(|v| v.parse().ok()).unwrap_or(240);
        let mut dump = std::env::var("PV_DUMP").ok().map(|p| std::fs::File::create(p).unwrap());
        let mut n = 0;
        while n < frames {
            let t = at + n as f64 / info.fps;
            let Some(img) = v.frame_for(t) else {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            };
            super::lit_keys(&img, w as usize, h as usize, &k, &mut base, &mut lit);
            if let Some(d) = dump.as_mut() {
                use std::io::Write;
                let on: Vec<String> = (0..128).filter(|&i| lit[i]).map(|i| i.to_string()).collect();
                let _ = writeln!(d, "{t:.3} {}", on.join(" "));
            }
            if n % 20 == 0 && dump.is_none() {
                let on: Vec<String> = (0..128).filter(|&i| lit[i]).map(|i| crate::ui::note_name(i as u8)).collect();
                println!("{t:.2}: {on:?}");
            }
            n += 1;
        }
    }
}
