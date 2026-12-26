//! The sheet-music page: the song printed as grand-staff lines on paper, a few lines at a time,
//! with a cursor at the playing position. The page scrolls a line at a time as the song plays.

use crate::gfx::glyphs;
use crate::gfx::{Blend, DrawList, Quad, K_INKSHAPE, K_RECT};
use crate::learn::{Grade, Learn};
use crate::scene::{glyph, lerp3, note_color, push_sym, push_text, text_width, Layout};
use crate::score::{Item, Measure, Score};
use crate::settings::Settings;
use crate::song::SongNote;
use crate::song::Player;

const PAPER: [f32; 3] = [0.93, 0.91, 0.86];
const INK: [f32; 3] = [0.025, 0.025, 0.035];
const FINGER: [f32; 3] = [0.10, 0.22, 0.62];
const WRONG: [f32; 3] = [0.75, 0.12, 0.08];
const CURSOR: [f32; 3] = [0.98, 0.42, 0.06];

// geometry of one system, in staff spaces from its top
const TREBLE_TOP: f32 = 5.5;
const BASS_TOP: f32 = 16.0;
const SYSTEM_H: f32 = 25.0;
const TITLE_H: f32 = 5.0;

/// Where the ink goes: the scene, or a card in the menu layer.
enum Sheet<'a> {
    List(&'a mut DrawList),
    Ui(&'a egui::Painter),
}

struct Ink<'a> {
    out: Sheet<'a>,
    sp: f32,
    /// fade for the whole system (0..1)
    a: f32,
    /// ink only lands between these y (the page's edge next to the keys)
    clip: (f32, f32),
}

impl Ink<'_> {
    fn fits(&self, y0: f32, y1: f32) -> bool {
        y0 >= self.clip.0 && y1 <= self.clip.1
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: [f32; 3], a: f32, r: f32) {
        if !self.fits(y, y + h) {
            return;
        }
        let a = a * self.a;
        match &mut self.out {
            Sheet::List(out) => out.push(Quad { rect: [x, y, w, h], color: [c[0], c[1], c[2], a], params: [r, 0.0, K_RECT, 0.0], extra: [1.0, 1.0, 0.0, 0.0], ..Default::default() }),
            Sheet::Ui(p) => {
                p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)), r, ui_color(c, a));
            }
        }
    }
    /// A thick line from (x0, y0) to (x1, y1).
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, th: f32, c: [f32; 3], a: f32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = (dx * dx + dy * dy).sqrt().max(0.01);
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        if !self.fits(y0.min(y1) - th, y0.max(y1) + th) {
            return;
        }
        let a = a * self.a;
        match &mut self.out {
            Sheet::List(out) => out.push(Quad {
                rect: [cx - len * 0.5, cy - th * 0.5, len, th],
                color: [c[0], c[1], c[2], a],
                params: [th * 0.15, 0.0, K_INKSHAPE, 0.0],
                extra: [dx / len, dy / len, 0.0, 0.0],
                ..Default::default()
            }),
            Sheet::Ui(p) => {
                p.line_segment([egui::pos2(x0, y0), egui::pos2(x1, y1)], egui::Stroke::new(th, ui_color(c, a)));
            }
        }
    }
    /// A tie from x0 to x1 at y, curving up (above the notes) or down.
    fn tie(&mut self, x0: f32, x1: f32, y: f32, up: bool, c: [f32; 3], a: f32) {
        let sp = self.sp;
        let w = (x1 - x0).max(sp * 0.8);
        let h = (sp * 0.45 + w * 0.06).min(sp * 1.1);
        let y_top = if up { y - h } else { y };
        if !self.fits(y_top, y_top + h) {
            return;
        }
        let a = a * self.a;
        match &mut self.out {
            Sheet::List(out) => out.push(Quad {
                rect: [x0, y_top, w, h],
                color: [c[0], c[1], c[2], a],
                params: [0.0, 0.0, K_INKSHAPE, 0.0],
                extra: [if up { 1.0 } else { -1.0 }, 0.0, 1.0, sp * 0.2],
                ..Default::default()
            }),
            Sheet::Ui(p) => {
                let k = if up { -h } else { h };
                let pts = (0..=12).map(|i| i as f32 / 12.0).map(|t| egui::pos2(x0 + w * t, y + k * 4.0 * t * (1.0 - t))).collect();
                p.add(egui::Shape::line(pts, egui::Stroke::new(sp * 0.16, ui_color(c, a))));
            }
        }
    }
    fn sym(&mut self, ch: char, cx: f32, cy: f32, h: f32, c: [f32; 3], a: f32) {
        if !self.fits(cy - h * 0.5, cy + h * 0.5) {
            return;
        }
        let a = a * self.a;
        match &mut self.out {
            Sheet::List(out) => push_sym(out, ch, cx, cy, h, c, a),
            Sheet::Ui(p) => {
                if let Some((_, frac)) = glyph(ch) {
                    let cell = h / frac.max(0.05);
                    ui_glyph(p, ch, egui::pos2(cx - cell * 0.5, cy - cell * 0.5), cell, ui_color(c, a));
                }
            }
        }
    }
    fn text(&mut self, t: &str, cx: f32, cy: f32, size: f32, c: [f32; 3], a: f32) {
        if !self.fits(cy - size * 0.5, cy + size * 0.5) {
            return;
        }
        let a = a * self.a;
        match &mut self.out {
            Sheet::List(out) => push_text(out, t, cx, cy, size, c, a, 0.0),
            Sheet::Ui(p) => {
                let mut pen = cx - text_width(t, size) * 0.5;
                for ch in t.chars() {
                    let at = egui::pos2(pen - glyphs::ORIGIN_EM[0] * size, cy + (0.36 - glyphs::ORIGIN_EM[1]) * size);
                    ui_glyph(p, ch, at, glyphs::CELL_EM * size, ui_color(c, a));
                    pen += glyph(ch).map_or(0.3, |g| g.1) * size;
                }
            }
        }
    }
}

fn ui_color(c: [f32; 3], a: f32) -> egui::Color32 {
    egui::Rgba::from_rgba_unmultiplied(c[0], c[1], c[2], a.clamp(0.0, 1.0)).into()
}

/// One glyph of the distance-field atlas on an egui painter, drawn sharp at its size on screen.
/// Each (glyph, size) becomes a small texture the first time it's needed.
fn ui_glyph(p: &egui::Painter, ch: char, min: egui::Pos2, cell: f32, col: egui::Color32) {
    type Cache = std::sync::Arc<egui::mutex::Mutex<std::collections::HashMap<(char, u32), egui::TextureHandle>>>;
    let Some((i, _)) = glyph(ch) else { return };
    let ctx = p.ctx();
    let ppp = ctx.pixels_per_point().max(0.1);
    let px = (cell * ppp).round().clamp(4.0, 512.0) as u32;
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::unique("music-glyphs")).clone());
    let id = {
        let mut m = cache.lock();
        if m.len() > 160 {
            m.clear(); // sizes from before the window was resized
        }
        m.entry((ch, px)).or_insert_with(|| ctx.load_texture("music-glyph", glyph_image(i, px as usize), egui::TextureOptions::LINEAR)).id()
    };
    // on whole pixels, so the edges stay crisp
    let snap = |v: f32| (v * ppp).round() / ppp;
    let r = egui::Rect::from_min_size(egui::pos2(snap(min.x), snap(min.y)), egui::Vec2::splat(px as f32 / ppp));
    p.image(id, r, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), col);
}

/// Cell `i` of the distance-field atlas as a white `px` by `px` image.
fn glyph_image(i: usize, px: usize) -> egui::ColorImage {
    let n = glyphs::CELL as usize;
    let (cx, cy) = ((i % glyphs::COLS as usize) * n, (i / glyphs::COLS as usize) * n);
    let at = |x: usize, y: usize| glyphs::ATLAS[(cy + y.min(n - 1)) * glyphs::ATLAS_W as usize + cx + x.min(n - 1)] as f32 / 255.0;
    let aa = 0.32 / (glyphs::SPREAD_EM * px as f32 / glyphs::CELL_EM).max(0.5);
    let mut img = egui::ColorImage::filled([px, px], egui::Color32::TRANSPARENT);
    for y in 0..px {
        for x in 0..px {
            let u = ((x as f32 + 0.5) / px as f32 * n as f32 - 0.5).max(0.0);
            let v = ((y as f32 + 0.5) / px as f32 * n as f32 - 0.5).max(0.0);
            let (x0, y0, fx, fy) = (u as usize, v as usize, u.fract(), v.fract());
            let f = (at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx) * (1.0 - fy) + (at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx) * fy;
            let a = smooth((f - 0.5 + aa) / (2.0 * aa));
            img.pixels[y * px + x] = egui::Color32::from_white_alpha((a * 255.0).round() as u8);
        }
    }
    img
}

/// Bottom-line step of a clef: E4 for treble, G2 for bass.
fn bottom_step(clef: u8) -> i32 {
    if clef == 0 { 30 } else { 18 }
}

/// Key signature positions (steps above the bottom line) for a clef.
fn key_steps(fifths: i8, clef: u8) -> Vec<(i32, bool)> {
    const SHARPS: [i32; 7] = [8, 5, 9, 6, 3, 7, 4];
    const FLATS: [i32; 7] = [4, 7, 3, 6, 2, 5, 1];
    let shift = if clef == 0 { 0 } else { -2 };
    let n = fifths.unsigned_abs().min(7) as usize;
    (0..n).map(|i| if fifths > 0 { (SHARPS[i] + shift, true) } else { (FLATS[i] + shift, false) }).collect()
}

/// Laid-out measure: x span and the x of each note column.
struct Placed {
    x0: f32,
    x1: f32,
    /// x where the prefix (clef / key / time change) ends and the notes begin
    notes_x: f32,
    cols: Vec<(f64, f32)>,
}

/// What the notes are drawn with: colors for the song's notes, or a drill's marks.
struct View<'a> {
    pos: f64,
    notes: &'a [SongNote],
    learn: Option<&'a Learn>,
    /// staves to print: 0 treble, 1 bass
    staves: &'a [u8],
    /// a color for the head of note `n` (sight-reading drills)
    mark: Option<&'a dyn Fn(u32) -> Option<[f32; 3]>>,
    /// highlight the playing measure and show the cursor
    cursor: bool,
}

struct System {
    first: usize,
    last: usize, // inclusive
    header_w: f32,
    placed: Vec<Placed>,
}

fn space_for(d: f64, sp: f32) -> f32 {
    let d = d.max(0.0625) as f32;
    sp * (1.8 + 1.5 * (d * 4.0).log2()).max(1.7)
}

/// Columns of a measure: (position in quarters, extra room before, room after).
fn columns(m: &Measure, sp: f32) -> Vec<(f64, f32, f32)> {
    let mut at: Vec<f64> = m.items.iter().filter(|i| !i.whole_bar).map(|i| i.at).collect();
    at.sort_by(|a, b| a.partial_cmp(b).unwrap());
    at.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let mut out = Vec::with_capacity(at.len());
    for (k, &a) in at.iter().enumerate() {
        let next = at.get(k + 1).copied().unwrap_or(m.len);
        let here = m.items.iter().filter(|i| (i.at - a).abs() < 1e-6 && !i.whole_bar);
        let mut before = 0.0f32;
        let mut after = 0.0f32;
        for it in here {
            let accs = it.heads.iter().filter(|h| h.show_acc).count();
            if accs > 0 {
                before = before.max(sp * (1.0 + 0.8 * (accs.min(3) as f32 - 1.0)));
            }
            if it.dots > 0 {
                after = after.max(sp * 0.6 * it.dots as f32);
            }
        }
        out.push((a, before, space_for(next - a, sp) + after));
    }
    out
}

fn prefix_w(prev: Option<&Measure>, m: &Measure, sp: f32) -> f32 {
    let Some(p) = prev else { return 0.0 };
    let mut w = 0.0;
    if p.clefs != m.clefs {
        w += sp * 2.8;
    }
    if p.fifths != m.fifths {
        w += sp * (m.fifths.unsigned_abs() as f32 * 1.0 + 1.0);
    }
    if (p.beats, p.beat_type) != (m.beats, m.beat_type) {
        w += sp * 2.8;
    }
    w
}

fn header_w(m: &Measure, show_time: bool, sp: f32) -> f32 {
    sp * (4.2 + m.fifths.unsigned_abs() as f32 * 1.0 + if show_time { 2.8 } else { 0.0 } + 1.0)
}

fn natural_w(m: &Measure, sp: f32) -> f32 {
    let cols = columns(m, sp);
    let w: f32 = cols.iter().map(|c| c.1 + c.2).sum();
    (sp * 1.6 + w + sp * 0.6).max(sp * 7.0)
}

fn layout(score: &Score, width: f32, sp: f32) -> Vec<System> {
    let avail = width - sp * 5.0;
    let ms = &score.measures;
    let mut systems = Vec::new();
    let mut i = 0;
    while i < ms.len() {
        let show_time = i == 0 || (ms[i - 1].beats, ms[i - 1].beat_type) != (ms[i].beats, ms[i].beat_type);
        let hw = header_w(&ms[i], show_time, sp);
        let mut widths: Vec<(f32, f32)> = Vec::new(); // (prefix, natural)
        let mut sum = 0.0;
        let mut j = i;
        while j < ms.len() {
            let pre = if j == i { 0.0 } else { prefix_w(Some(&ms[j - 1]), &ms[j], sp) };
            let w = natural_w(&ms[j], sp);
            if j > i && hw + sum + pre + w > avail {
                break;
            }
            widths.push((pre, w));
            sum += pre + w;
            j += 1;
            if widths.len() >= 8 {
                break;
            }
        }
        // stretch to the full width (the last line only when it is mostly full)
        let room = avail - hw;
        let fixed: f32 = widths.iter().map(|w| w.0).sum();
        let natural: f32 = widths.iter().map(|w| w.1).sum();
        let mut k = (room - fixed) / natural.max(1.0);
        if j >= ms.len() && k > 1.35 {
            k = 1.0;
        }
        let k = k.max(0.5);
        let mut x = sp * 3.0 + hw;
        let mut placed = Vec::new();
        for (n, &(pre, w)) in widths.iter().enumerate() {
            let m = &ms[i + n];
            let x0 = x;
            let notes_x = x0 + pre;
            let ww = w * k;
            let cols = columns(m, sp);
            let natural_cols: f32 = cols.iter().map(|c| c.1 + c.2).sum();
            let inner = ww - sp * 2.2;
            let ck = inner / natural_cols.max(1.0);
            let mut cx = notes_x + sp * 1.6;
            let mut pc = Vec::with_capacity(cols.len());
            for (a, before, after) in cols {
                cx += before * ck.min(1.5);
                pc.push((a, cx));
                cx += after * ck + before * (ck - ck.min(1.5));
            }
            x = notes_x + ww;
            placed.push(Placed { x0, x1: x, notes_x, cols: pc });
        }
        systems.push(System { first: i, last: j - 1, header_w: hw, placed });
        i = j;
    }
    systems
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// x of position q (quarters into the measure) on a placed measure.
fn x_at(p: &Placed, len: f64, q: f64) -> f32 {
    let mut pts: Vec<(f64, f32)> = p.cols.clone();
    if pts.is_empty() {
        pts.push((0.0, (p.notes_x + p.x1) * 0.5 - (p.x1 - p.notes_x) * 0.3));
    }
    pts.push((len, p.x1 - 1.0));
    if q <= pts[0].0 {
        return pts[0].1;
    }
    for w in pts.windows(2) {
        if q <= w[1].0 {
            let k = ((q - w[0].0) / (w[1].0 - w[0].0).max(1e-9)) as f32;
            return w[0].1 + (w[1].1 - w[0].1) * k;
        }
    }
    pts.last().unwrap().1
}

/// The page fills the y range [top, bottom).
pub fn draw(s: &Settings, lay: &Layout, pl: &Player, score: &Score, learn: Option<&Learn>, top: f32, bottom: f32, out: &mut DrawList) {
    if out.overlay_from.is_none() {
        out.begin_overlay(Blend::Alpha);
    } else {
        out.begin(Blend::Alpha);
    }
    out.glow_mask = Some((top, bottom));
    let sp = ((lay.h / 800.0).clamp(0.6, 2.5) * 8.0).min(lay.w / 130.0).max(5.0);
    // paper
    out.push(Quad { rect: [0.0, top, lay.w, bottom - top], color: [PAPER[0], PAPER[1], PAPER[2], 1.0], params: [0.0, 0.0, K_RECT, 0.0], extra: [1.0, 1.0, 0.0, 0.0], ..Default::default() });
    if score.measures.is_empty() {
        return;
    }
    let systems = layout(score, lay.w, sp);
    let pos = pl.pos;
    let cur_m = score.measure_at(pos.max(0.0));
    let cur_sys = systems.iter().position(|y| cur_m <= y.last).unwrap_or(0);
    let title_h = if score.title.is_empty() { sp } else { TITLE_H * sp };
    let sys_top = |k: usize| title_h + k as f32 * SYSTEM_H * sp;
    // the playing line stays at the top; move on to the next one just before this one ends
    let target = |k: usize| (sys_top(k) - sp * 0.5).max(0.0) * if k == 0 { 0.0 } else { 1.0 };
    let mut scroll = target(cur_sys);
    if cur_sys + 1 < systems.len() {
        let last = &score.measures[systems[cur_sys].last];
        let span = ((last.end - last.start) * 0.6).clamp(0.05, 0.7);
        let f = smooth(((pos - (last.end - span)) / span) as f32);
        scroll += (target(cur_sys + 1) - scroll) * f;
    }
    // never scroll past the end of the music
    let total = sys_top(systems.len()) + sp;
    scroll = scroll.min((total - (bottom - top)).max(0.0));
    // where the keys are, systems only show whole (the far edge of the window cuts them)
    let keys_below = lay.bottom;
    if !score.title.is_empty() {
        let y = top + sp * 2.8 - scroll;
        if y > top - sp * 2.0 && (keys_below || y > top + sp) {
            push_text(out, &score.title, lay.w * 0.5, y, sp * 2.1, INK, 0.9, 0.0);
        }
    }
    // next to the keys, a line shows only when its staves fit; ink past the edge is left out
    let clip = if keys_below { (f32::MIN, bottom) } else { (top, f32::MAX) };
    for (k, sys) in systems.iter().enumerate() {
        let y = top + sys_top(k) - scroll;
        let staves_top = y + (TREBLE_TOP - 1.0) * sp;
        let staves_bot = y + (BASS_TOP + 5.0) * sp;
        if staves_bot < top || staves_top > bottom {
            continue;
        }
        let fits = if keys_below { staves_bot <= bottom } else { staves_top >= top };
        if !fits && k != cur_sys {
            continue;
        }
        let mut ink = Ink { out: Sheet::List(&mut *out), sp, a: 1.0, clip };
        let view = View { pos, notes: &pl.song.notes, learn, staves: &[0, 1], mark: None, cursor: k == cur_sys };
        draw_system(&mut ink, s, score, sys, 0.0, y, &view, cur_m, systems.get(k + 1).is_some());
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_system(ink: &mut Ink, s: &Settings, score: &Score, sys: &System, x: f32, y: f32, view: &View, cur_m: usize, more: bool) {
    let sp = ink.sp;
    let lw = (sp * 0.11).max(1.0);
    let staff_top = [y + TREBLE_TOP * sp, y + BASS_TOP * sp];
    let staff_bot = [staff_top[0] + 4.0 * sp, staff_top[1] + 4.0 * sp];
    let x_start = x + sp * 3.0;
    let x_end = sys.placed.last().map(|p| p.x1).unwrap_or(x_start + sys.header_w);
    let ms = &score.measures;
    let first = &ms[sys.first];
    let pos = view.pos;
    let (top_st, low_st) = (view.staves[0] as usize, view.staves[view.staves.len() - 1] as usize);
    let (y_top, y_bot) = (staff_top[top_st], staff_bot[low_st]);
    let staves = || view.staves.iter().map(|s| *s as usize);

    // current measure and cursor (under the notes)
    if view.cursor && cur_m >= sys.first && cur_m <= sys.last {
        let p = &sys.placed[cur_m - sys.first];
        let m = &ms[cur_m];
        let (yt, yb) = (y_top - sp * 2.0, y_bot + sp * 2.0);
        ink.rect(p.notes_x, yt, p.x1 - p.notes_x, yb - yt, [1.0, 0.86, 0.45], 0.22, sp * 0.4);
        let x = x_at(p, m.len, m.quarters_at(pos));
        let lead = if pos < m.start { 0.45 } else { 0.85 };
        ink.rect(x - sp * 0.16, yt, sp * 0.32, yb - yt, CURSOR, lead, sp * 0.16);
    }

    // staves, brace line, clefs, key and time
    for st in staves() {
        for l in 0..5 {
            let ly = staff_top[st] + l as f32 * sp;
            ink.rect(x_start, ly - lw * 0.5, x_end - x_start, lw, INK, 0.85, 0.0);
        }
    }
    ink.rect(x_start - lw * 0.5, y_top, lw * 1.4, y_bot - y_top, INK, 0.95, 0.0);
    if view.staves.len() > 1 {
        ink.rect(x_start - sp * 1.1, y_top, sp * 0.42, y_bot - y_top, INK, 0.95, sp * 0.2);
    }
    // measure number
    if sys.first > 0 {
        ink.text(&(sys.first + 1).to_string(), x_start + sp * 0.6, y_top - sp * 1.6, sp * 1.25, [0.35, 0.35, 0.4], 0.9);
    }
    let show_time = sys.first == 0 || (ms[sys.first - 1].beats, ms[sys.first - 1].beat_type) != (first.beats, first.beat_type);
    let mut hx = x_start + sp * 0.6;
    for st in staves() {
        draw_clef(ink, first.clefs[st], hx + sp * 1.4, staff_bot[st], 1.0);
    }
    hx += sp * 4.0;
    for st in staves() {
        draw_key(ink, first.fifths, first.clefs[st], hx, staff_bot[st]);
    }
    hx += first.fifths.unsigned_abs() as f32 * sp;
    if show_time {
        for st in staves() {
            draw_time(ink, first, hx + sp * 1.3, staff_bot[st]);
        }
    }

    for (n, p) in sys.placed.iter().enumerate() {
        let mi = sys.first + n;
        let m = &ms[mi];
        // changes at the start of the measure
        if n > 0 {
            let prev = &ms[mi - 1];
            let mut x = p.x0 + sp * 0.4;
            if prev.clefs != m.clefs {
                for st in staves() {
                    if prev.clefs[st] != m.clefs[st] {
                        draw_clef(ink, m.clefs[st], x + sp * 1.0, staff_bot[st], 0.75);
                    }
                }
                x += sp * 2.8;
            }
            if prev.fifths != m.fifths {
                for st in staves() {
                    draw_key(ink, m.fifths, m.clefs[st], x, staff_bot[st]);
                }
                x += sp * (m.fifths.unsigned_abs() as f32 + 1.0);
            }
            if (prev.beats, prev.beat_type) != (m.beats, m.beat_type) {
                for st in staves() {
                    draw_time(ink, m, x + sp * 1.2, staff_bot[st]);
                }
            }
        }
        // bar line (a double one at the very end)
        let last_bar = mi + 1 == ms.len();
        if last_bar {
            ink.rect(p.x1 - sp * 1.0, y_top, lw * 1.2, y_bot - y_top, INK, 0.95, 0.0);
            ink.rect(p.x1 - sp * 0.5, y_top, sp * 0.5, y_bot - y_top, INK, 0.95, 0.0);
        } else {
            ink.rect(p.x1 - lw * 0.6, y_top, lw * 1.2, y_bot - y_top, INK, 0.95, 0.0);
        }
        draw_measure(ink, s, score, mi, p, &staff_bot, view, sys, more);
    }
}

fn draw_clef(ink: &mut Ink, clef: u8, cx: f32, bottom: f32, scale: f32) {
    let sp = ink.sp;
    if clef == 0 {
        ink.sym('\u{1d11e}', cx, bottom - 1.9 * sp, sp * 7.6 * scale, INK, 0.95);
    } else {
        ink.sym('\u{1d122}', cx, bottom - 2.6 * sp, sp * 3.6 * scale, INK, 0.95);
    }
}

fn draw_key(ink: &mut Ink, fifths: i8, clef: u8, x: f32, bottom: f32) {
    let sp = ink.sp;
    for (i, (rel, sharp)) in key_steps(fifths, clef).into_iter().enumerate() {
        let y = bottom - rel as f32 * sp * 0.5;
        let g = if sharp { "\u{266f}" } else { "\u{266d}" };
        ink.text(g, x + i as f32 * sp + sp * 0.5, y + if sharp { 0.0 } else { -sp * 0.45 }, sp * 2.3, INK, 0.95);
    }
}

fn draw_time(ink: &mut Ink, m: &Measure, cx: f32, bottom: f32) {
    let sp = ink.sp;
    ink.text(&m.beats.to_string(), cx, bottom - 3.0 * sp, sp * 2.75, INK, 0.95);
    ink.text(&m.beat_type.to_string(), cx, bottom - 1.0 * sp, sp * 2.75, INK, 0.95);
}

/// Stem direction of each item (by index), shared across a beam group.
fn stems_up(m: &Measure) -> Vec<bool> {
    let mut up = vec![true; m.items.len()];
    let voices = |st: u8| -> Vec<u8> {
        let mut v: Vec<u8> = m.items.iter().filter(|i| i.staff == st && !i.rest).map(|i| i.voice).collect();
        v.sort();
        v.dedup();
        v
    };
    let vs = [voices(0), voices(1)];
    let mid = |st: u8| bottom_step(m.clefs[st as usize]) + 4;
    let mut group: std::collections::HashMap<u32, (i32, i32, u8)> = Default::default();
    for it in m.items.iter().filter(|i| i.beam > 0 && !i.heads.is_empty()) {
        let e = group.entry(it.beam).or_insert((i32::MAX, i32::MIN, it.staff));
        e.0 = e.0.min(it.heads[0].step);
        e.1 = e.1.max(it.heads.last().unwrap().step);
    }
    for (i, it) in m.items.iter().enumerate() {
        if it.heads.is_empty() {
            continue;
        }
        let v = &vs[it.staff as usize];
        if v.len() > 1 {
            up[i] = v[0] == it.voice;
            continue;
        }
        let (lo, hi) = if it.beam > 0 {
            let g = group[&it.beam];
            (g.0, g.1)
        } else {
            (it.heads[0].step, it.heads.last().unwrap().step)
        };
        let md = mid(it.staff);
        up[i] = (md - lo) > (hi - md);
    }
    up
}

#[allow(clippy::too_many_arguments)]
fn draw_measure(ink: &mut Ink, s: &Settings, score: &Score, mi: usize, p: &Placed, staff_bot: &[f32; 2], view: &View, sys: &System, more: bool) {
    let sp = ink.sp;
    let m = &score.measures[mi];
    let pos = view.pos;
    let notes = view.notes;
    let up = stems_up(m);
    let col_x = |at: f64| -> f32 { p.cols.iter().find(|c| (c.0 - at).abs() < 1e-6).map(|c| c.1).unwrap_or(p.notes_x + sp * 2.0) };
    let step_y = |st: u8, step: i32| staff_bot[st as usize] - (step - bottom_step(m.clefs[st as usize])) as f32 * sp * 0.5;
    let stem_w = (sp * 0.12).max(1.0);
    let voices_on = |st: u8| {
        let mut v: Vec<u8> = m.items.iter().filter(|i| i.staff == st).map(|i| i.voice).collect();
        v.sort();
        v.dedup();
        v
    };
    let vs = [voices_on(0), voices_on(1)];
    // stem tips, per item, so beams can join them
    let mut tips: Vec<Option<(f32, f32)>> = vec![None; m.items.len()];
    // beams first: they fix where their stems end
    let mut groups: Vec<u32> = m.items.iter().filter(|i| i.beam > 0).map(|i| i.beam).collect();
    groups.sort();
    groups.dedup();
    let head_w = |it: &Item| if it.kind == 0 { sp * 1.7 } else { sp * 1.25 };
    let stem_x = |it: &Item, u: bool| {
        let x = col_x(it.at);
        if u { x + head_w(it) * 0.5 - stem_w * 0.5 } else { x - head_w(it) * 0.5 + stem_w * 0.5 }
    };
    for g in groups {
        let idx: Vec<usize> = (0..m.items.len()).filter(|&i| m.items[i].beam == g && !m.items[i].heads.is_empty()).collect();
        if idx.len() < 2 {
            continue;
        }
        let u = up[idx[0]];
        let natural = |i: usize| {
            let it = &m.items[i];
            if u { step_y(it.staff, it.heads.last().unwrap().step) - 3.5 * sp } else { step_y(it.staff, it.heads[0].step) + 3.5 * sp }
        };
        let (fi, la) = (idx[0], *idx.last().unwrap());
        let (x0, x1) = (stem_x(&m.items[fi], u), stem_x(&m.items[la], u));
        let mut y0 = natural(fi);
        let dy = (natural(la) - y0).clamp(-sp, sp);
        let slope = dy / (x1 - x0).max(1.0);
        // every stem at least 2.5 spaces long
        let mut shift: f32 = 0.0;
        for &i in &idx {
            let it = &m.items[i];
            let x = stem_x(it, u);
            let yl = y0 + slope * (x - x0);
            if u {
                let need = step_y(it.staff, it.heads.last().unwrap().step) - 2.5 * sp;
                shift = shift.max(yl - need);
            } else {
                let need = step_y(it.staff, it.heads[0].step) + 2.5 * sp;
                shift = shift.max(need - yl);
            }
        }
        y0 += if u { -shift } else { shift };
        let yl = |x: f32| y0 + slope * (x - x0);
        let th = sp * 0.48;
        let inward = if u { 1.0 } else { -1.0 };
        let col = INK;
        ink.line(x0, yl(x0) + inward * th * 0.5, x1, yl(x1) + inward * th * 0.5, th, col, 0.95);
        // 16ths and 32nds: more beams between neighbours, or a stub
        for level in [4u8, 5] {
            let off = inward * (th * 0.5 + sp * 0.75 * (level - 3) as f32);
            for (k, &i) in idx.iter().enumerate() {
                if m.items[i].kind < level {
                    continue;
                }
                let xa = stem_x(&m.items[i], u);
                let next = idx.get(k + 1).filter(|&&j| m.items[j].kind >= level);
                let prev = k > 0 && m.items[idx[k - 1]].kind >= level;
                if let Some(&j) = next {
                    let xb = stem_x(&m.items[j], u);
                    ink.line(xa, yl(xa) + off, xb, yl(xb) + off, th, col, 0.95);
                } else if !prev {
                    let dir = if k + 1 < idx.len() { 1.0 } else { -1.0 };
                    let xb = xa + dir * sp * 1.2;
                    ink.line(xa.min(xb), yl(xa.min(xb)) + off, xa.max(xb), yl(xa.max(xb)) + off, th, col, 0.95);
                }
            }
        }
        for &i in &idx {
            let x = stem_x(&m.items[i], u);
            tips[i] = Some((x, yl(x)));
        }
        // tuplet number over the group
        let tup = m.items[idx[0]].tuplet;
        if tup > 1 {
            let xm = (x0 + x1) * 0.5;
            ink.text(&tup.to_string(), xm, yl(xm) - inward * sp * 1.3, sp * 1.4, INK, 0.9);
        }
    }

    for (i, it) in m.items.iter().enumerate() {
        let st = it.staff;
        let bottom = staff_bot[st as usize];
        let multi = vs[st as usize].len() > 1;
        let voice_shift = if multi { if vs[st as usize][0] == it.voice { -2.0 * sp } else { 2.0 * sp } } else { 0.0 };
        if it.rest {
            let x = if it.whole_bar { (p.notes_x + p.x1) * 0.5 } else { col_x(it.at) };
            let mid = bottom - 2.0 * sp + voice_shift;
            match if it.whole_bar { 0 } else { it.kind } {
                0 => ink.rect(x - sp * 0.65, mid - sp, sp * 1.3, sp * 0.5, INK, 0.95, 0.0),
                1 => ink.rect(x - sp * 0.65, mid - sp * 0.5, sp * 1.3, sp * 0.5, INK, 0.95, 0.0),
                2 => ink.sym('\u{1d13d}', x, mid, sp * 2.9, INK, 0.95),
                3 => ink.sym('\u{1d13e}', x, mid - sp * 0.1, sp * 1.9, INK, 0.95),
                _ => ink.sym('\u{1d13f}', x, mid + sp * 0.4, sp * 2.8, INK, 0.95),
            }
            for d in 0..it.dots {
                ink.rect(x + sp * (1.1 + 0.6 * d as f32), mid - sp * 0.7, sp * 0.4, sp * 0.4, INK, 0.95, sp * 0.2);
            }
            continue;
        }
        if it.heads.is_empty() {
            continue;
        }
        let u = up[i];
        let x = col_x(it.at);
        let hw = head_w(it);
        // heads a step apart sit on both sides of the stem
        let mut side = vec![0.0f32; it.heads.len()];
        if u {
            for k in 1..it.heads.len() {
                if it.heads[k].step - it.heads[k - 1].step == 1 && side[k - 1] == 0.0 {
                    side[k] = 1.0;
                }
            }
        } else {
            for k in (0..it.heads.len().saturating_sub(1)).rev() {
                if it.heads[k + 1].step - it.heads[k].step == 1 && side[k + 1] == 0.0 {
                    side[k] = -1.0;
                }
            }
        }
        let bl = bottom_step(m.clefs[st as usize]);
        let mut acc_col: Vec<(i32, usize)> = Vec::new();
        for (k, h) in it.heads.iter().enumerate().rev() {
            let hx = x + side[k] * (hw - stem_w);
            let hy = step_y(st, h.step);
            let rel = h.step - bl;
            // ledger lines
            let mut l = -2;
            while l >= rel {
                ink.rect(hx - hw * 0.8, bottom - l as f32 * sp * 0.5 - stem_w * 0.5, hw * 1.6, stem_w, INK, 0.9, 0.0);
                l -= 2;
            }
            let mut l = 10;
            while l <= rel {
                ink.rect(hx - hw * 0.8, bottom - l as f32 * sp * 0.5 - stem_w * 0.5, hw * 1.6, stem_w, INK, 0.9, 0.0);
                l += 2;
            }
            // color: sounding notes light up; your missed notes go red; the other hand is faint
            let note = (h.note != crate::score::NONE).then(|| h.note as usize).filter(|&n| n < notes.len());
            let mut c = INK;
            let mut a = 0.95;
            if let Some(n) = note {
                let sn = &notes[n];
                if sn.start <= pos && pos < sn.end {
                    c = lerp3(note_color(s, sn.pitch, 100, sn.ch).map(|v| v.min(1.0)), INK, 0.3);
                }
                if let Some(l) = view.learn {
                    if l.active() && !l.target.get(n).copied().unwrap_or(true) {
                        a = 0.4;
                    }
                    if l.grade.get(n).is_some_and(|g| *g == Grade::Missed) {
                        c = WRONG;
                    }
                }
            }
            if let Some(m) = view.mark.and_then(|f| f(h.note)) {
                c = m;
            }
            let g = match it.kind {
                0 => '\u{1d15d}',
                1 => '\u{1d157}',
                _ => '\u{1d158}',
            };
            ink.sym(g, hx, hy, sp * 1.02, c, a);
            if h.show_acc {
                let col = acc_col.iter().filter(|(s2, _)| (s2 - h.step).abs() < 6).map(|c| c.1 + 1).max().unwrap_or(0);
                acc_col.push((h.step, col));
                let ax = x - hw * 0.5 - sp * 0.75 - col as f32 * sp * 0.85 + side[k].min(0.0) * hw;
                let (glyph, dy) = match h.alter {
                    1 => ("\u{266f}", 0.0),
                    -1 => ("\u{266d}", -0.45),
                    0 => ("\u{266e}", 0.0),
                    2 => ("x", 0.0),
                    _ => ("\u{266d}\u{266d}", -0.45),
                };
                ink.text(glyph, ax, hy + dy * sp, sp * 2.2, INK, a);
            }
            for d in 0..it.dots {
                let dy = if rel % 2 == 0 { -sp * 0.5 } else { 0.0 };
                ink.rect(x + hw * 0.5 + sp * (0.35 + 0.55 * d as f32) + side.iter().cloned().fold(0.0, f32::max) * hw, hy + dy - sp * 0.2, sp * 0.4, sp * 0.4, c, a, sp * 0.2);
            }
            // tie to the same pitch in the next note of this voice
            if h.tie {
                let tie_up = !u;
                let ty = hy + if tie_up { -sp * 0.55 } else { sp * 0.55 };
                let x0 = hx + hw * 0.55;
                let next_x = m.items.iter().filter(|j| j.staff == st && j.voice == it.voice && j.at > it.at + 1e-6 && j.heads.iter().any(|q| q.pitch == h.pitch)).map(|j| col_x(j.at)).next();
                let x1 = match next_x {
                    Some(nx) => nx - hw * 0.55,
                    None => {
                        if mi < sys.last {
                            let np = &sys.placed[mi + 1 - sys.first];
                            let nm = &score.measures[mi + 1];
                            nm.items.iter().filter(|j| j.staff == st && j.voice == it.voice && j.heads.iter().any(|q| q.pitch == h.pitch)).map(|j| x_at(np, nm.len, j.at)).next().unwrap_or(np.notes_x + sp * 1.5) - hw * 0.55
                        } else if more || mi + 1 < score.measures.len() {
                            p.x1 + sp * 0.8
                        } else {
                            x0 + sp * 1.5
                        }
                    }
                };
                ink.tie(x0, x1, ty, tie_up, INK, a * 0.95);
            }
        }
        // stem and flags
        if it.kind >= 1 {
            let sx = stem_x(it, u);
            let lo_y = step_y(st, it.heads[0].step);
            let hi_y = step_y(st, it.heads.last().unwrap().step);
            let (from, tip) = match tips[i] {
                Some((_, ty)) => (if u { lo_y } else { hi_y }, ty),
                None => {
                    let mut t = if u { hi_y - 3.5 * sp } else { lo_y + 3.5 * sp };
                    // notes far outside the staff have stems that reach its middle line
                    let mid_y = bottom - 2.0 * sp;
                    t = if u { t.min(mid_y) } else { t.max(mid_y) };
                    if it.kind >= 4 {
                        t += if u { -0.5 * sp } else { 0.5 * sp };
                    }
                    (if u { lo_y } else { hi_y }, t)
                }
            };
            let (y0, y1) = if from < tip { (from, tip) } else { (tip, from) };
            ink.rect(sx - stem_w * 0.5, y0, stem_w, y1 - y0, INK, 0.95, 0.0);
            if tips[i].is_none() && it.kind >= 3 {
                for f in 0..(it.kind - 2).min(3) {
                    let fy = tip + if u { f as f32 * 0.9 * sp } else { -(f as f32) * 0.9 * sp };
                    let (dx, dy) = if u { (0.85, 1.6) } else { (0.85, -1.6) };
                    ink.line(sx, fy, sx + dx * sp, fy + dy * sp, sp * 0.38, INK, 0.95);
                    ink.line(sx + dx * sp, fy + dy * sp, sx + dx * sp * 1.05, fy + dy * sp * 1.6, sp * 0.22, INK, 0.95);
                }
            }
            tips[i] = Some((sx, tip));
        }
        // finger numbers: above the treble staff's notes, below the bass staff's
        if s.learn.fingers {
            let fingers: Vec<u8> = it
                .heads
                .iter()
                .filter(|h| !h.tied)
                .filter_map(|h| notes.get(h.note as usize))
                .map(|n| n.finger)
                .filter(|f| *f > 0)
                .collect();
            if !fingers.is_empty() {
                let size = sp * if fingers.len() > 2 { 1.3 } else { 1.45 };
                let gap = size * 0.8;
                let hi_y = step_y(st, it.heads.last().unwrap().step);
                let lo_y = step_y(st, it.heads[0].step);
                let tip = tips[i].map(|t| t.1);
                if st == 0 {
                    let mut y = hi_y - sp * 1.4;
                    if let Some(t) = tip.filter(|_| u) {
                        y = y.min(t - sp * 0.9);
                    }
                    for (k, f) in fingers.iter().rev().enumerate() {
                        ink.text(&f.to_string(), x, y - k as f32 * gap, size, FINGER, 0.95);
                    }
                } else {
                    let mut y = lo_y + sp * 1.4;
                    if let Some(t) = tip.filter(|_| !u) {
                        y = y.max(t + sp * 0.9);
                    }
                    for (k, f) in fingers.iter().enumerate() {
                        ink.text(&f.to_string(), x, y + k as f32 * gap, size, FINGER, 0.95);
                    }
                }
            }
        }
    }
}

/// A drill's bars on a card.
pub struct Card<'a> {
    pub score: &'a Score,
    /// 0 treble, 1 bass
    pub staves: &'a [u8],
    /// cursor position in the score's seconds
    pub cursor: Option<f64>,
    /// a color for the head of note `n`
    pub mark: &'a dyn Fn(u32) -> Option<[f32; 3]>,
    /// a wrong key to print: (position in the score's seconds, staff, step, alteration)
    pub wrong: Option<(f64, u8, i32, i8)>,
    /// everything before this position is hidden (the reading eye has to be ahead)
    pub cover: Option<f64>,
}

/// Staff spaces above the first staff and below the last on a card.
const CARD_ROOM: f32 = 5.0;

/// The biggest staff space (up to `max`) that fits the music on one line `width` across.
fn card_space(score: &Score, width: f32, max: f32) -> f32 {
    let mut sp = max;
    while sp > 3.0 && layout(score, width, sp).len() > 1 {
        sp *= 0.96;
    }
    sp
}

/// How tall a card's paper is at this width.
pub fn card_height(score: &Score, staves: &[u8], width: f32, max: f32) -> f32 {
    let sp = card_space(score, width, max);
    (2.0 * CARD_ROOM + if staves.len() > 1 { BASS_TOP - TREBLE_TOP + 4.0 } else { 4.0 }) * sp
}

/// Print a drill's bars on paper filling `rect` (made with `card_height`).
pub fn draw_card(p: &egui::Painter, rect: egui::Rect, s: &Settings, card: &Card, max: f32) {
    p.rect_filled(rect, 12.0, ui_color(PAPER, 1.0));
    let score = card.score;
    let sp = card_space(score, rect.width(), max);
    let systems = layout(score, rect.width(), sp);
    let Some(sys) = systems.first() else { return };
    // centered: short music isn't stretched to the full width
    let x1 = sys.placed.last().map_or(0.0, |p| p.x1);
    let shift = rect.left() + (rect.width() - x1 - sp * 2.0) * 0.5;
    let sys = System {
        first: sys.first,
        last: sys.last,
        header_w: sys.header_w,
        placed: sys.placed.iter().map(|q| Placed { x0: q.x0 + shift, x1: q.x1 + shift, notes_x: q.notes_x + shift, cols: q.cols.iter().map(|c| (c.0, c.1 + shift)).collect() }).collect(),
    };
    let y = rect.top() + (CARD_ROOM - if card.staves[0] == 0 { TREBLE_TOP } else { BASS_TOP }) * sp;
    let clipped = p.with_clip_rect(rect.intersect(p.clip_rect()));
    let mut ink = Ink { out: Sheet::Ui(&clipped), sp, a: 1.0, clip: (f32::MIN, f32::MAX) };
    let pos = card.cursor.unwrap_or(0.0);
    let view = View { pos, notes: &[], learn: None, staves: card.staves, mark: Some(card.mark), cursor: card.cursor.is_some() };
    draw_system(&mut ink, s, score, &sys, shift, y, &view, score.measure_at(pos.max(0.0)), false);
    if let Some(at) = card.cover.filter(|c| *c > 0.0) {
        let mi = score.measure_at(at);
        let (m, q) = (&score.measures[mi], &sys.placed[mi]);
        let x0 = sys.placed[0].notes_x - sp * 1.6;
        let done = at >= score.measures.last().map_or(0.0, |m| m.end);
        let x1 = if done { rect.right() } else { x_at(q, m.len, m.quarters_at(at)) + sp * 0.75 };
        let hide = egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1.max(x0), rect.bottom()));
        // paper over it, with bare staff lines
        ink.rect(hide.left(), hide.top() + 12.0, hide.width(), hide.height() - 24.0, PAPER, 1.0, 0.0);
        let end = hide.right().min(sys.placed.last().map_or(0.0, |p| p.x1));
        for &st in card.staves {
            let top = y + if st == 0 { TREBLE_TOP } else { BASS_TOP } * sp;
            for i in 0..5 {
                let lw = (sp * 0.12).max(1.0);
                ink.rect(hide.left(), top + i as f32 * sp - lw * 0.5, end - hide.left(), lw, INK, 0.35, 0.0);
            }
        }
    }
    // the wrong key, where it would be written
    if let Some((at, st, step, alter)) = card.wrong {
        let mi = score.measure_at(at + 1e-6);
        let (m, q) = (&score.measures[mi], &sys.placed[mi]);
        let x = x_at(q, m.len, m.quarters_at(at));
        let bottom = y + (if st == 0 { TREBLE_TOP } else { BASS_TOP } + 4.0) * sp;
        let rel = step - bottom_step(m.clefs[st as usize]);
        // far off the staff it would leave the paper
        if (-9..=17).contains(&rel) {
            let hy = bottom - rel as f32 * sp * 0.5;
            let lw = (sp * 0.12).max(1.0);
            let mut l = -2;
            while l >= rel {
                ink.rect(x - sp, bottom - l as f32 * sp * 0.5 - lw * 0.5, sp * 2.0, lw, WRONG, 0.7, 0.0);
                l -= 2;
            }
            let mut l = 10;
            while l <= rel {
                ink.rect(x - sp, bottom - l as f32 * sp * 0.5 - lw * 0.5, sp * 2.0, lw, WRONG, 0.7, 0.0);
                l += 2;
            }
            ink.sym('\u{1d158}', x, hy, sp * 1.02, WRONG, 0.75);
            let key = crate::score::key_alters(m.fifths)[step.rem_euclid(7) as usize];
            if alter != key {
                let (g, dy) = match alter {
                    1 => ("\u{266f}", 0.0),
                    -1 => ("\u{266d}", -0.45),
                    _ => ("\u{266e}", 0.0),
                };
                ink.text(g, x - sp * 1.4, hy + dy * sp, sp * 2.2, WRONG, 0.75);
            }
        }
    }
}
