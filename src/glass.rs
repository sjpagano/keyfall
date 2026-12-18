//! The "glass" look of the menus: fonts, colors, frosted panels, switches, sliders and icons.

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

pub const ACCENT: Color32 = Color32::from_rgb(139, 123, 255);
pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(182, 168, 255);
pub const INK: Color32 = Color32::from_rgb(236, 235, 255);
pub const DIM: Color32 = Color32::from_rgb(167, 163, 207);
pub const FAINT: Color32 = Color32::from_rgb(118, 113, 158);

/// Frosted panel fill (drawn over the notes).
static CLARITY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(600);

/// How see-through the glass is (0 solid .. 1 clear); set from the settings every frame.
pub fn set_clarity(c: f32) {
    CLARITY.store((c.clamp(0.0, 1.0) * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
}

pub fn clarity() -> f32 {
    CLARITY.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0
}

pub fn glass_fill() -> Color32 {
    // a light violet veil: the blurred scene's own colors carry the panel
    let a = egui::lerp(235.0..=70.0, clarity()) as u8;
    Color32::from_rgba_unmultiplied(34, 28, 74, a)
}

/// A frosted pane: soft shadow, see-through tint over the blurred scene, a sheen at the top and a
/// light rim. (The blur itself is done by the renderer for the rects the menu reports.)
pub fn paint_glass(p: &egui::Painter, r: Rect, radius: f32) {
    p.add(egui::Shadow { offset: [0, 14], blur: 40, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(r, CornerRadius::same(radius as u8)));
    p.rect_filled(r, radius, glass_fill());
    let sheen = Rect::from_min_max(r.min, egui::pos2(r.right(), r.top() + (r.height() * 0.5).min(160.0)));
    p.add(egui::Shape::mesh(rounded_gradient(sheen, radius, Color32::from_white_alpha(22), Color32::TRANSPARENT, true)));
    // a bright rim, strongest along the top edge, like light catching the glass
    p.rect_stroke(r, radius, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 44)), egui::StrokeKind::Inside);
    let top = Rect::from_min_max(r.min, egui::pos2(r.right(), r.top() + radius));
    p.with_clip_rect(top).rect_stroke(r, radius, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 60)), egui::StrokeKind::Inside);
}

/// A rounded rectangle filled with a top-to-bottom gradient (only the top corners rounded if `top_only`).
pub fn rounded_gradient(r: Rect, rad: f32, top: Color32, bot: Color32, top_only: bool) -> egui::Mesh {
    let rad = rad.min(r.width() / 2.0).min(r.height() / 2.0);
    let mut pts = vec![];
    let br = if top_only { 0.0 } else { rad };
    let corners = [(r.right() - br, r.bottom() - br, 0.0f32, br), (r.left() + br, r.bottom() - br, 90.0, br), (r.left() + rad, r.top() + rad, 180.0, rad), (r.right() - rad, r.top() + rad, 270.0, rad)];
    for (cx, cy, a0, cr) in corners {
        for i in 0..=6 {
            let a = (a0 + 90.0 * i as f32 / 6.0).to_radians();
            pts.push(egui::pos2(cx + a.cos() * cr, cy + a.sin() * cr));
        }
    }
    let col = |y: f32| lerp_color(top, bot, ((y - r.top()) / r.height()).clamp(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.center(), col(r.center().y));
    for p in &pts {
        mesh.colored_vertex(*p, col(p.y));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    mesh
}

pub fn glass_stroke() -> Stroke {
    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 30))
}

/// A soft white layer for cards and rows inside a panel.
pub fn tint(a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, a)
}

pub fn glass_frame(radius: u8) -> egui::Frame {
    egui::Frame::new()
        .fill(glass_fill())
        .stroke(glass_stroke())
        .corner_radius(CornerRadius::same(radius))
        .shadow(egui::Shadow { offset: [0, 14], blur: 40, spread: 0, color: Color32::from_black_alpha(90) })
}

pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

/// Onest for text (semibold for titles), egui's own fonts behind it for symbols.
pub fn install_fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert("ui".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/Onest-Regular.ttf"))));
    f.font_data.insert("ui-sb".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/Onest-SemiBold.ttf"))));
    let fallback = f.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    f.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "ui".into());
    let mut sb = vec!["ui-sb".to_string()];
    sb.extend(fallback);
    f.families.insert(egui::FontFamily::Name("semibold".into()), sb);
    ctx.set_fonts(f);
}

/// An on/off switch with its label on the left, filling the row.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: impl Into<egui::WidgetText>) -> Response {
    let w = ui.available_width().max(120.0);
    let galley = label.into().into_galley(ui, Some(egui::TextWrapMode::Wrap), w - 62.0, egui::TextStyle::Body);
    let h = (galley.size().y + 10.0).max(32.0);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, galley.text()));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(resp.id, *on);
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect.expand2(egui::vec2(6.0, 0.0)), 8.0, tint(10));
        }
        let text_col = if ui.is_enabled() { Color32::from_rgb(222, 220, 240) } else { FAINT };
        p.galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, text_col);
        let sw = Rect::from_center_size(egui::pos2(rect.right() - 21.0, rect.center().y), egui::vec2(40.0, 24.0));
        let off = tint(40);
        p.rect_filled(sw, 12.0, lerp_color(off, ACCENT, t));
        let x = egui::lerp(sw.left() + 12.0..=sw.right() - 12.0, t);
        p.circle_filled(egui::pos2(x, sw.center().y + 1.0), 9.5, Color32::from_black_alpha(50));
        p.circle_filled(egui::pos2(x, sw.center().y), 9.0, Color32::WHITE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A slider with a white knob, an accent fill and the number beside it.
pub fn knob_slider<N: egui::emath::Numeric>(ui: &mut Ui, v: &mut N, r: std::ops::RangeInclusive<N>, decimals: usize, log: bool) -> Response {
    let (lo, hi) = (r.start().to_f64(), r.end().to_f64());
    let w = (ui.available_width() - 66.0).max(60.0);
    let resp = knob_rail(ui, v, r.clone(), decimals, log, w);
    let mut d = egui::DragValue::new(v).range(r).fixed_decimals(decimals);
    if log {
        d = d.speed(((hi - lo) / 400.0).max(1.0));
    }
    let dv = ui.add_sized([56.0, 26.0], d);
    let mut resp = resp | dv.clone();
    if dv.changed() {
        resp.mark_changed();
    }
    resp
}

/// Just the rail and knob of `knob_slider`, `w` wide.
pub fn knob_rail<N: egui::emath::Numeric>(ui: &mut Ui, v: &mut N, r: std::ops::RangeInclusive<N>, decimals: usize, log: bool, w: f32) -> Response {
    let (lo, hi) = (r.start().to_f64(), r.end().to_f64());
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), Sense::click_and_drag());
    let inner = rect.shrink2(egui::vec2(9.0, 0.0));
    let to_t = |x: f64| -> f64 {
        if log && lo > 0.0 { ((x.max(lo)).ln() - lo.ln()) / (hi.ln() - lo.ln()) } else { (x - lo) / (hi - lo).max(1e-12) }
    };
    let from_t = |t: f64| -> f64 {
        if log && lo > 0.0 { (lo.ln() + t * (hi.ln() - lo.ln())).exp() } else { lo + t * (hi - lo) }
    };
    if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
        let t = ((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0) as f64;
        let mut nv = from_t(t);
        if N::INTEGRAL {
            nv = nv.round();
        } else {
            let k = 10f64.powi(decimals as i32);
            nv = (nv * k).round() / k;
        }
        let nv = nv.clamp(lo.min(hi), lo.max(hi));
        if (nv - v.to_f64()).abs() > 1e-12 {
            *v = N::from_f64(nv);
            resp.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let t = to_t(v.to_f64()).clamp(0.0, 1.0) as f32;
        let hot = resp.hovered() || resp.dragged();
        rail(ui.painter(), inner, rect.center().y, t, hot, ui.is_enabled());
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Paint a rail from `inner.left()` to `inner.right()` filled to `t`, with a knob.
pub fn rail(p: &egui::Painter, inner: Rect, y: f32, t: f32, hot: bool, enabled: bool) {
    let rail = Rect::from_center_size(egui::pos2(inner.center().x, y), egui::vec2(inner.width() + 6.0, 6.0));
    p.rect_filled(rail, 3.0, tint(36));
    let x = inner.left() + inner.width() * t;
    let fill = if enabled { ACCENT } else { FAINT };
    p.rect_filled(Rect::from_min_max(rail.min, egui::pos2(x.max(rail.left() + 6.0), rail.max.y)), 3.0, fill);
    if hot {
        p.circle_filled(egui::pos2(x, y), 13.0, Color32::from_rgba_unmultiplied(139, 123, 255, 60));
    }
    p.circle_filled(egui::pos2(x, y + 1.0), 8.5, Color32::from_black_alpha(70));
    p.circle_filled(egui::pos2(x, y), 8.0, if enabled { Color32::WHITE } else { DIM });
}

/// A small rounded tab; filled when chosen.
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> Response {
    let font = if on { semibold(13.5) } else { egui::FontId::proportional(13.5) };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let size = egui::vec2(galley.size().x + 22.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let (fill, col) = if on {
        (ACCENT, Color32::from_rgb(16, 12, 40))
    } else if resp.hovered() {
        (tint(26), Color32::WHITE)
    } else {
        (tint(12), Color32::from_rgb(200, 197, 225))
    };
    p.rect_filled(rect, 15.0, fill);
    p.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A floating rounded button with an optional icon (Menu, Update...).
pub fn pill_button(ui: &mut Ui, ic: Option<Icon>, text: &str, accent: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), semibold(14.0), Color32::WHITE);
    let iw = if ic.is_some() { 24.0 } else { 0.0 };
    let size = egui::vec2(galley.size().x + iw + 32.0, 40.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    let col = if accent {
        p.add(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(rect, CornerRadius::same(20)));
        p.rect_filled(rect, 20.0, if resp.hovered() { ACCENT_LIGHT } else { ACCENT });
        Color32::from_rgb(16, 12, 40)
    } else {
        paint_glass(p, rect, 20.0);
        if resp.hovered() {
            p.rect_filled(rect, 20.0, tint(18));
        }
        INK
    };
    let mut x = rect.left() + 16.0;
    if let Some(k) = ic {
        icon(p, k, egui::pos2(x + 9.0, rect.center().y), 18.0, col);
        x += iw;
    }
    p.galley_with_override_text_color(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A song progress bar. Returns (the response, the position under the pointer while held).
pub fn progress(ui: &mut Ui, w: f32, t: f32) -> (Response, Option<f32>) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 28.0), Sense::click_and_drag());
    let inner = rect.shrink2(egui::vec2(8.0, 0.0));
    let held = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked() || resp.drag_stopped()).map(|p| ((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0));
    let shown = held.unwrap_or(t).clamp(0.0, 1.0);
    let hot = resp.hovered() || resp.dragged();
    let p = ui.painter();
    let y = rect.center().y;
    let bar = Rect::from_min_max(egui::pos2(inner.left(), y - 2.5), egui::pos2(inner.right(), y + 2.5));
    p.rect_filled(bar, 2.5, tint(36));
    let x = inner.left() + inner.width() * shown;
    p.rect_filled(Rect::from_min_max(bar.min, egui::pos2(x.max(bar.left() + 5.0), bar.max.y)), 2.5, ACCENT_LIGHT);
    if hot {
        p.circle_filled(egui::pos2(x, y), 7.0, Color32::WHITE);
    }
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), held)
}

/// A row of options as one rounded control; the chosen one is filled.
pub fn segmented(ui: &mut Ui, v: &mut String, opts: &[(&str, &str)]) -> Response {
    let w = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 10.0, Color32::from_black_alpha(70));
    let n = opts.len().max(1) as f32;
    let cw = (rect.width() - 6.0) / n;
    for (i, (val, label)) in opts.iter().enumerate() {
        let r = Rect::from_min_size(egui::pos2(rect.left() + 3.0 + cw * i as f32, rect.top() + 3.0), egui::vec2(cw, rect.height() - 6.0));
        let id = resp.id.with(i);
        let b = ui.interact(r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = v.as_str() == *val;
        if b.clicked() && !on {
            *v = val.to_string();
            resp.mark_changed();
        }
        if on {
            p.rect_filled(r, 8.0, ACCENT);
        } else if b.hovered() {
            p.rect_filled(r, 8.0, tint(16));
        }
        let col = if on { Color32::from_rgb(16, 12, 40) } else { Color32::from_rgb(200, 197, 225) };
        let font = if on { semibold(14.0) } else { egui::FontId::proportional(14.0) };
        p.text(r.center(), egui::Align2::CENTER_CENTER, *label, font, col);
    }
    resp
}

/// Icons for the menu rail and buttons, drawn with lines so they stay sharp at any size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Look,
    Song,
    Learn,
    Clip,
    Sound,
    Gear,
    Play,
    Pause,
    Stop,
    Close,
    Menu,
    People,
}

pub fn icon(p: &egui::Painter, kind: Icon, c: Pos2, size: f32, col: Color32) {
    let s = size / 24.0;
    let pt = |x: f32, y: f32| egui::pos2(c.x + (x - 12.0) * s, c.y + (y - 12.0) * s);
    let st = Stroke::new(2.0 * s.max(0.75), col);
    let line = |a: (f32, f32), b: (f32, f32)| p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    match kind {
        Icon::Look => {
            p.circle_stroke(c, 8.0 * s, st);
            // the left half filled
            let pts: Vec<Pos2> = (0..=16).map(|i| {
                let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 16.0;
                egui::pos2(c.x + a.cos() * 8.0 * s, c.y - a.sin() * 8.0 * s)
            }).collect();
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        Icon::Song => {
            line((9.0, 18.0), (9.0, 6.0));
            line((9.0, 6.0), (19.0, 4.0));
            line((19.0, 4.0), (19.0, 16.0));
            p.circle_filled(pt(7.0, 18.0), 2.8 * s, col);
            p.circle_filled(pt(17.0, 16.0), 2.8 * s, col);
        }
        Icon::Learn => {
            p.add(egui::Shape::closed_line(vec![pt(3.0, 9.0), pt(12.0, 4.5), pt(21.0, 9.0), pt(12.0, 13.5)], st));
            line((7.0, 11.0), (7.0, 16.0));
            line((17.0, 11.0), (17.0, 16.0));
            p.add(egui::Shape::line(vec![pt(7.0, 16.0), pt(12.0, 18.5), pt(17.0, 16.0)], st));
        }
        Icon::Clip => {
            p.rect_stroke(Rect::from_min_max(pt(4.0, 6.0), pt(20.0, 18.0)), 2.0 * s, st, egui::StrokeKind::Middle);
            p.circle_filled(c, 3.0 * s, col);
        }
        Icon::Sound => {
            p.add(egui::Shape::convex_polygon(vec![pt(4.0, 9.0), pt(8.0, 9.0), pt(13.0, 5.0), pt(13.0, 19.0), pt(8.0, 15.0), pt(4.0, 15.0)], col, Stroke::NONE));
            let arc: Vec<Pos2> = (0..=10).map(|i| {
                let a = -0.9 + 1.8 * i as f32 / 10.0;
                pt(13.0 + a.cos() * 5.0, 12.0 + a.sin() * 5.0)
            }).collect();
            p.add(egui::Shape::line(arc, st));
        }
        Icon::Gear => {
            p.circle_stroke(c, 3.4 * s, st);
            for i in 0..8 {
                let a = std::f32::consts::TAU * i as f32 / 8.0;
                let (dx, dy) = (a.cos(), a.sin());
                p.line_segment([egui::pos2(c.x + dx * 6.5 * s, c.y + dy * 6.5 * s), egui::pos2(c.x + dx * 9.5 * s, c.y + dy * 9.5 * s)], st);
            }
            p.circle_stroke(c, 6.5 * s, st);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(vec![pt(8.0, 5.0), pt(19.0, 12.0), pt(8.0, 19.0)], col, Stroke::NONE));
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(pt(7.0, 5.0), pt(10.5, 19.0)), 1.0, col);
            p.rect_filled(Rect::from_min_max(pt(13.5, 5.0), pt(17.0, 19.0)), 1.0, col);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(pt(6.0, 6.0), pt(18.0, 18.0)), 2.5 * s, col);
        }
        Icon::Close => {
            line((6.5, 6.5), (17.5, 17.5));
            line((17.5, 6.5), (6.5, 17.5));
        }
        Icon::Menu => {
            line((5.0, 7.0), (19.0, 7.0));
            line((5.0, 12.0), (19.0, 12.0));
            line((5.0, 17.0), (19.0, 17.0));
        }
        Icon::People => {
            // two heads and shoulders, one a little behind the other
            p.circle_stroke(pt(9.0, 8.5), 3.2 * s, st);
            p.circle_stroke(pt(16.0, 9.5), 2.6 * s, st);
            let arc = |cx: f32, cy: f32, r: f32| -> Vec<Pos2> {
                (0..=12).map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    pt(cx + a.cos() * r, cy + a.sin() * r)
                }).collect()
            };
            p.add(egui::Shape::line(arc(9.0, 19.5, 5.5), st));
            p.add(egui::Shape::line(arc(16.5, 19.0, 4.2), st));
        }
    }
}

/// A five-pointed star, filled or outlined.
pub fn star(p: &egui::Painter, c: Pos2, r: f32, filled: bool, col: Color32) {
    let pts: Vec<Pos2> = (0..10)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 5.0;
            let rr = if i % 2 == 0 { r } else { r * 0.45 };
            egui::pos2(c.x + a.cos() * rr, c.y + a.sin() * rr)
        })
        .collect();
    if filled {
        // not convex: fill as triangles from the middle
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, col);
        for q in &pts {
            mesh.colored_vertex(*q, col);
        }
        for i in 0..10u32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
        }
        p.add(egui::Shape::mesh(mesh));
    } else {
        p.add(egui::Shape::closed_line(pts, Stroke::new(1.5, col)));
    }
}

/// A round button with an icon (close, stop...).
pub fn icon_button(ui: &mut Ui, kind: Icon, size: f32, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(rect.center(), size / 2.0, tint(22));
    }
    icon(p, kind, rect.center(), size * 0.6, if resp.hovered() { Color32::WHITE } else { DIM });
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

/// A filled accent button (the main action on a screen).
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).font(semibold(14.5)).color(Color32::from_rgb(16, 12, 40)))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(12))
            .min_size(egui::vec2(0.0, 38.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}
