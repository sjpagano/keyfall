//! Preview pictures for the look gallery, drawn by the real renderer: a short phrase is played
//! with each look's settings off screen, and the last frame becomes the card's picture.

use crate::gfx::{DrawList, Gfx};
use crate::scene::{Layout, Scene};
use crate::song::{Player, Song, SongEvent};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const W: u32 = 448;
pub const H: u32 = 224;
/// drawn this many times bigger, then shrunk, so glow sizes and line widths look as they do full screen
const SS: u32 = 3;

#[derive(Default)]
pub struct Thumbs {
    done: HashMap<PathBuf, (Option<SystemTime>, egui::TextureHandle)>,
    failed: HashMap<PathBuf, Option<SystemTime>>,
}

impl Thumbs {
    /// The pictures made so far, for the menu.
    pub fn textures(&self) -> HashMap<PathBuf, egui::TextureId> {
        self.done.iter().map(|(p, (_, t))| (p.clone(), t.id())).collect()
    }

    /// Load the saved pictures, then make the next missing (or out of date) one: one per call,
    /// as drawing a look takes a moment. Pictures are kept in `cache` for next time.
    pub fn step(&mut self, gfx: &mut Gfx, ctx: &egui::Context, presets: &[PathBuf], cache: &Path) {
        let missing: Vec<PathBuf> = presets
            .iter()
            .filter(|p| {
                let m = mtime(p);
                self.done.get(*p).is_none_or(|d| d.0 != m) && self.failed.get(*p).is_none_or(|f| *f != m)
            })
            .cloned()
            .collect();
        let mut rendered = false;
        for path in missing {
            let m = mtime(&path);
            let file = cache.join(cache_name(&path, m));
            let img = match load_png(&file) {
                Some(img) => img,
                None if rendered => continue,
                None => {
                    rendered = true;
                    match render(gfx, &path) {
                        Some(img) => {
                            save_png(&file, &img);
                            img
                        }
                        None => {
                            self.failed.insert(path, m);
                            continue;
                        }
                    }
                }
            };
            let tex = ctx.load_texture(format!("look-{}", path.display()), img, egui::TextureOptions::LINEAR);
            self.done.insert(path, (m, tex));
        }
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The look's name, when its file last changed and this app's version (drawing may change).
fn cache_name(p: &Path, m: Option<SystemTime>) -> String {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let secs = m.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("{stem}-{secs}-{}.png", crate::appinfo::VERSION)
}

fn load_png(p: &Path) -> Option<egui::ColorImage> {
    let img = image::open(p).ok()?.to_rgba8();
    if img.width() != W || img.height() != H {
        return None;
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([W as usize, H as usize], img.as_raw()))
}

fn save_png(p: &Path, img: &egui::ColorImage) {
    let dir = p.parent().unwrap_or(Path::new("."));
    let _ = std::fs::create_dir_all(dir);
    // drop this look's older pictures
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem_of = |n: &str| n.rsplitn(3, '-').nth(2).map(String::from);
    if let (Some(stem), Ok(rd)) = (stem_of(&name), std::fs::read_dir(dir)) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n != name && n.ends_with(".png") && stem_of(&n).as_deref() == Some(stem.as_str()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    if let Some(buf) = image::RgbaImage::from_raw(W, H, raw) {
        let _ = buf.save(p);
    }
}

/// A few bars in C: a melody on top, broken chords below, with some notes held at the keys
/// when the picture is taken.
fn phrase() -> Song {
    let mut ev = Vec::new();
    let mut note = |t: f64, len: f64, p: u8, v: u8, ch: u8| {
        ev.push(SongEvent { t, bytes: [0x90 | ch, p, v], track: ch });
        ev.push(SongEvent { t: t + len, bytes: [0x80 | ch, p, 0], track: ch });
    };
    let b = 0.42; // one beat
    let melody: [(f64, f64, u8); 14] = [
        (0.0, 1.0, 76), (1.0, 0.5, 74), (1.5, 0.5, 72), (2.0, 1.0, 74), (3.0, 1.0, 79),
        (4.0, 1.5, 81), (5.5, 0.5, 79), (6.0, 1.0, 77), (7.0, 1.0, 76),
        (8.0, 0.5, 72), (8.5, 0.5, 74), (9.0, 1.0, 76), (10.0, 0.5, 79), (10.5, 2.5, 84),
    ];
    for (t, l, p) in melody {
        note(t * b, l * b * 0.95, p, 100, 0);
    }
    let chords: [(f64, [u8; 3]); 6] = [(0.0, [48, 55, 64]), (2.0, [43, 50, 59]), (4.0, [45, 52, 60]), (6.0, [41, 48, 57]), (8.0, [48, 55, 64]), (10.0, [43, 55, 62])];
    for (t, c) in chords {
        for (i, p) in c.iter().enumerate() {
            note((t + i as f64 * 0.5) * b, (2.0 - i as f64 * 0.5) * b * 0.95, *p, 84, 1);
        }
    }
    ev.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap());
    Song::from_events("preview".into(), ev, 14.0 * b)
}

fn render(gfx: &mut Gfx, path: &Path) -> Option<egui::ColorImage> {
    let mut s = crate::settings::preset_look(path).ok()?;
    // the middle of the keyboard, so the notes are big enough to see on a small card
    s.layout.first_key = 36;
    s.layout.last_key = 96;
    s.layout.show_keyboard = true;
    if s.layout.key_length > 0.0 {
        s.layout.key_length = s.layout.key_length.min(4.5);
    } else {
        s.layout.keyboard_height = s.layout.keyboard_height.min(0.25);
    }
    s.layout.keyboard_position = "bottom".into();
    let (bw, bh) = (W * SS, H * SS);
    // stop mid-phrase: some notes landing, more on the way
    let mut frames = play(gfx, &mut s, phrase(), bw, bh, &[3.3]);
    let (buf, bgra) = frames.pop()?;
    shrink(&buf, bgra, bw, bh, SS)
}

/// Developer tool (PV_LOOKBOOK=dir): every look drawn full size at a few moments of a song,
/// saved as PNGs, to compare looks side by side.
pub fn lookbook(gfx: &mut Gfx, presets: &[PathBuf], dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let only = std::env::var("PV_LOOKBOOK_ONLY").unwrap_or_default();
    let times: Vec<f64> = std::env::var("PV_LOOKBOOK_T").unwrap_or("3.3".into()).split(',').filter_map(|t| t.trim().parse().ok()).collect();
    let (w, h) = std::env::var("PV_LOOKBOOK_SIZE")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
        .unwrap_or((1280u32, 720u32));
    let song = std::env::var("PV_LOOKBOOK_SONG").ok().and_then(|p| Song::load(Path::new(&p)).ok());
    for path in presets {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if !only.is_empty() && !only.split(',').any(|o| stem.contains(o)) {
            continue;
        }
        let Ok(mut s) = crate::settings::preset_look(path) else { continue };
        if std::env::var("PV_LOOKBOOK_BENCH").is_ok() {
            // CPU cost of simulating and laying out one frame (what sits between a key press and the GPU)
            let lay = Layout::new(&s, w as f32, h as f32);
            let mut scene = Scene::new();
            let mut player = Player::new(song.clone().unwrap_or_else(phrase), 0.0);
            let mut list = DrawList::default();
            let mut due = Vec::new();
            let dt = 1.0 / 60.0;
            let (mut sum, mut max, mut n) = (0.0f64, 0.0f64, 0usize);
            for f in 0..(times.last().copied().unwrap_or(60.0) / dt) as usize {
                let now = f as f64 * dt;
                let t0 = std::time::Instant::now();
                due.clear();
                player.advance(dt, f64::INFINITY, &mut due);
                for e in &due {
                    scene.midi(e.bytes, now, true, &s);
                }
                scene.update(now, dt as f32, &s, &lay);
                scene.build(now, &s, &lay, Some(&player), None, false, &mut list);
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                sum += ms;
                max = max.max(ms);
                n += 1;
            }
            crate::log!("bench {stem}: {:.3} ms avg, {:.3} ms max per frame", sum / n.max(1) as f64, max);
            continue;
        }
        let frames = play(gfx, &mut s, song.clone().unwrap_or_else(phrase), w, h, &times);
        for ((buf, bgra), t) in frames.iter().zip(&times) {
            if let Some(img) = shrink(buf, *bgra, w, h, 1) {
                let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(b) = image::RgbaImage::from_raw(w, h, raw) {
                    let _ = b.save(dir.join(format!("{stem}@{t}.png")));
                }
            }
        }
        crate::log!("lookbook: {stem}");
    }
}

/// Play `song` with look `s` off screen and grab the frames at `times` (seconds, ascending).
fn play(gfx: &mut Gfx, s: &mut crate::settings::Settings, song: Song, bw: u32, bh: u32, times: &[f64]) -> Vec<(Vec<u8>, bool)> {
    s.learn.sheet_music = false;
    s.labels.on_notes = false;
    s.labels.fingers = false;
    s.metronome.visual = false;
    let (w, h) = (bw as f32, bh as f32);
    let lay = Layout::new(s, w, h);
    let mut scene = Scene::new();
    let mut player = Player::new(song, 0.0);
    let mut list = DrawList::default();
    let mut off = gfx.offscreen(bw, bh);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let dt = 1.0 / 30.0;
    let smoke = s.smoke.enabled;
    let mut due = Vec::new();
    let mut f = 0usize;
    for &t in times {
        let frames = (t / dt) as usize;
        while f <= frames {
            let now = f as f64 * dt;
            due.clear();
            player.advance(dt, f64::INFINITY, &mut due);
            for e in &due {
                scene.midi(e.bytes, now, true, s);
            }
            scene.update(now, dt as f32, s, &lay);
            // smoke builds up over time, so it is drawn every frame near the end; everything else only at the end
            if (smoke && f + 45 >= frames) || f + 2 >= frames {
                scene.build(now, s, &lay, Some(&player), None, false, &mut list);
                list.dt = dt as f32;
                gfx.render_preview(&mut off, &list, s, now as f32, &mut buf);
            }
            f += 1;
        }
        out.push((buf.clone(), off.bgra));
    }
    out
}

/// Shrink ss x ss blocks into one pixel (averaging in linear light, as the eye would).
fn shrink(buf: &[u8], bgra: bool, bw: u32, bh: u32, ss: u32) -> Option<egui::ColorImage> {
    let (pw, ph) = (bw / ss, bh / ss);
    if buf.len() < (bw * bh * 4) as usize {
        return None;
    }
    let lin: Vec<f32> = (0..256).map(|i| (i as f32 / 255.0).powf(2.2)).collect();
    let (r, b) = if bgra { (2, 0) } else { (0, 2) };
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    let n = (ss * ss) as f32;
    for y in 0..ph {
        for x in 0..pw {
            let mut acc = [0f32; 3];
            for dy in 0..ss {
                let row = ((y * ss + dy) * bw) as usize;
                for dx in 0..ss {
                    let i = (row + (x * ss + dx) as usize) * 4;
                    acc[0] += lin[buf[i + r] as usize];
                    acc[1] += lin[buf[i + 1] as usize];
                    acc[2] += lin[buf[i + b] as usize];
                }
            }
            let o = ((y * pw + x) * 4) as usize;
            for c in 0..3 {
                out[o + c] = ((acc[c] / n).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
            }
            out[o + 3] = 255;
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([pw as usize, ph as usize], &out))
}
