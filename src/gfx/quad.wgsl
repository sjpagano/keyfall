// One instanced shader draws every 2D element: note bars, keys, glows, particles, rings, background.
// Output is premultiplied alpha into an HDR (rgba16f) scene target. rgb > alpha means "adds light".

struct Globals { screen: vec2<f32>, time: f32, pad: f32 };
@group(0) @binding(0) var<uniform> g: Globals;

struct VIn {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,   // x, y, w, h in pixels
    @location(1) color: vec4<f32>,  // linear rgb (HDR allowed), alpha
    @location(2) params: vec4<f32>, // corner radius / thickness, glow margin px, kind, glow strength
    @location(3) extra: vec4<f32>,  // kind-specific
    @location(4) extra2: vec4<f32>, // kind-specific
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) extra2: vec4<f32>,
};

@vertex
fn vs_main(v: VIn) -> VOut {
    let corner = vec2<f32>(f32(v.vi & 1u), f32((v.vi >> 1u) & 1u));
    let half_size = v.rect.zw * 0.5;
    let margin = v.params.y;
    let local = (corner * 2.0 - 1.0) * (half_size + vec2<f32>(margin));
    let p = v.rect.xy + half_size + local;
    var o: VOut;
    o.pos = vec4<f32>(p.x / g.screen.x * 2.0 - 1.0, 1.0 - p.y / g.screen.y * 2.0, 0.0, 1.0);
    o.local = local;
    o.half_size = half_size;
    o.color = v.color;
    o.params = v.params;
    o.extra = v.extra;
    o.extra2 = v.extra2;
    return o;
}

fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn glow_of(d: f32, margin: f32, strength: f32) -> f32 {
    if (margin <= 0.0 || strength <= 0.0) { return 0.0; }
    let x = max(d, 0.0) / margin;
    return exp(-x * 4.0) * (1.0 - smoothstep(0.8, 1.0, x)) * strength;
}

@fragment
fn fs_main(v: VOut) -> @location(0) vec4<f32> {
    let kind = i32(v.params.z + 0.5);
    let hs = max(v.half_size, vec2<f32>(0.0001));
    let uv = clamp(v.local / hs * 0.5 + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let c = v.color;
    let margin = v.params.y;

    // 5: vertical gradient background (extra.rgb = bottom color)
    if (kind == 5) {
        return vec4<f32>(mix(c.rgb, v.extra.rgb, uv.y), 1.0);
    }
    // 4: soft glowing dot / ellipse (particles, flares, stars)
    if (kind == 4) {
        let d = length(v.local / hs);
        let a = (exp(-d * d * 3.5) + 0.6 * smoothstep(0.35, 0.0, d)) * (1.0 - smoothstep(0.85, 1.0, d)) * c.a;
        return vec4<f32>(c.rgb * a, 0.0);
    }
    // 6: ring (ripples). rect is the circle's bounding square, params.x = thickness
    if (kind == 6) {
        let d = abs(length(v.local) - hs.x) - v.params.x * 0.5;
        let fill = 1.0 - smoothstep(-0.8, 0.8, d);
        let glow = glow_of(d, margin, v.params.w);
        return vec4<f32>(c.rgb * (fill + glow) * c.a, 0.0);
    }

    // 7: light beam. extra.x/y = alpha at top/bottom; soft horizontal falloff
    if (kind == 7) {
        let fx = v.local.x / hs.x;
        let across = exp(-fx * fx * 3.0) * (1.0 - smoothstep(0.85, 1.0, abs(fx)));
        let fade = mix(v.extra.x, v.extra.y, uv.y);
        return vec4<f32>(c.rgb * across * fade * c.a, 0.0);
    }

    let r = min(v.params.x, min(hs.x, hs.y));
    let d = sd_box(v.local, hs, r);
    let fill = 1.0 - smoothstep(-0.7, 0.7, d);

    // 8: soft drop shadow (darkens what is below). margin = blur radius
    if (kind == 8) {
        let a = (1.0 - smoothstep(-margin, margin, d)) * c.a;
        return vec4<f32>(0.0, 0.0, 0.0, a);
    }

    // 1 / 2: white / black piano keys.
    // extra.x = 1 when the note edge is at the bottom of the key, extra.y = pressed (0..1)
    // extra2.rgb = light color (linear), extra2.w = light amount
    if (kind == 1 || kind == 2) {
        var t = uv.y;
        if (v.extra.x > 0.5) { t = 1.0 - uv.y; }
        let pressed = v.extra.y;
        let light = v.extra2.rgb;
        let la = v.extra2.w;
        let sx = v.local.x / hs.x;
        var col = mix(c.rgb, light, la);
        if (kind == 1) {
            // ivory top surface, darker front lip that shrinks when pressed
            let lip = mix(0.075, 0.035, pressed);
            let lip_start = 1.0 - lip;
            let front = smoothstep(lip_start - 0.004, lip_start + 0.004, t);
            let top_shade = mix(0.55, 1.0, smoothstep(0.0, 0.12, t)) * mix(0.95, 1.03, t);
            let fshade = 0.70 - 0.18 * clamp((t - lip_start) / max(lip, 0.001), 0.0, 1.0);
            var shade = mix(top_shade, fshade, front);
            shade += 0.10 * smoothstep(lip_start - 0.014, lip_start, t) * (1.0 - front);
            shade *= 1.0 - 0.08 * smoothstep(0.7, 1.0, abs(sx));
            shade *= 1.0 - 0.45 * smoothstep(hs.x - 1.3, hs.x, abs(v.local.x));
            shade *= mix(1.0, 0.93, pressed);
            col = col * shade + light * la * 0.45 * (1.0 - t) * (1.0 - front);
        } else {
            // glossy black key: top face, side bevels, lighter front bevel, specular streak
            let bevel = mix(0.14, 0.06, pressed);
            let b0 = 1.0 - bevel;
            let fb = smoothstep(b0 - 0.008, b0 + 0.008, t);
            let side = smoothstep(0.6, 0.85, abs(sx)) * (1.0 - fb);
            let k = mix(0.5, 1.0, smoothstep(0.0, 0.8, t));
            var add = 0.010 * exp(-pow((sx + 0.3) / 0.14, 2.0)) * smoothstep(0.04, 0.35, t) * (1.0 - fb);
            add += 0.006 * side;
            add += fb * (0.010 + 0.022 * clamp((t - b0) / bevel, 0.0, 1.0));
            add += 0.030 * smoothstep(b0 - 0.02, b0, t) * (1.0 - fb);
            let tint = mix(vec3<f32>(1.0), light * 3.0 + vec3<f32>(0.2), la);
            col = col * k + vec3<f32>(add) * tint + light * la * 0.35 * (1.0 - t);
        }
        let glow = glow_of(d, margin, v.params.w);
        return vec4<f32>(col * fill * c.a + light * la * glow, fill * c.a);
    }

    // 0: glowing rounded bar (notes, lines). extra.x/y = alpha at top/bottom, extra.z = rim highlight,
    // extra.w = gradient (+ darkens top, - darkens bottom), extra2.x/y = outline width / brightness
    let fade = mix(v.extra.x, v.extra.y, uv.y);
    let rim = smoothstep(-3.0, -0.2, d) * fill * v.extra.z;
    let glow = glow_of(d, margin, v.params.w) * (1.0 - fill);
    var grad = 1.0;
    if (v.extra.w > 0.0) { grad = 1.0 - v.extra.w * (1.0 - uv.y); }
    if (v.extra.w < 0.0) { grad = 1.0 + v.extra.w * uv.y; }
    var outline = 0.0;
    if (v.extra2.x > 0.0) {
        outline = smoothstep(-v.extra2.x - 0.7, -v.extra2.x + 0.7, d) * fill * (v.extra2.y - 1.0);
    }
    let rgb = c.rgb * (fill * (grad * (1.0 + rim * 1.5) + outline) + glow) * fade * c.a;
    return vec4<f32>(rgb, fill * fade * c.a);
}
