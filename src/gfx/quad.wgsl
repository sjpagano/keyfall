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
    var p = v.rect.xy + half_size + local;
    if (i32(v.params.z + 0.5) == 9) {
        // streak: rotate so local +x points along extra.xy
        let d = v.extra.xy;
        p = v.rect.xy + half_size + vec2<f32>(local.x * d.x - local.y * d.y, local.x * d.y + local.y * d.x);
    }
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

fn hash2(q: vec2<f32>) -> f32 {
    return fract(sin(dot(q, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
fn vnoise(x: vec2<f32>) -> f32 {
    let i = floor(x);
    let f = fract(x);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn fbm(x0: vec2<f32>) -> f32 {
    var x = x0;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 5; i++) {
        v += a * vnoise(x);
        x = vec2<f32>(x.x * 1.6 + x.y * 1.2, -x.x * 1.2 + x.y * 1.6) + vec2<f32>(3.1, 1.7);
        a *= 0.5;
    }
    return v;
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
    // 9: spark streak. Head at +x, tail fades. rect w = length, h = thickness.
    if (kind == 9) {
        let q = vec2<f32>(max(abs(v.local.x) - (hs.x - hs.y), 0.0), v.local.y) / hs.y;
        let core = exp(-dot(q, q) * 2.5);
        let t = clamp(v.local.x / hs.x * 0.5 + 0.5, 0.0, 1.0);
        let a = core * (0.08 + 0.92 * t * t) * c.a;
        let hot = mix(c.rgb, vec3<f32>(max(c.r, max(c.g, c.b))), 0.5 * t * t * core);
        return vec4<f32>(hot * a, 0.0);
    }
    // 10: animated sky (additive). color = accent, extra.rgb = accent2, extra2.x = time*motion,
    // extra2.y = style (1 nebula, 2 aurora), params.w = brightness
    if (kind == 10) {
        let aspect = g.screen.x / g.screen.y;
        let P = vec2<f32>(uv.x * aspect, uv.y);
        let t = v.extra2.x;
        var col = vec3<f32>(0.0);
        if (v.extra2.y < 1.5) {
            let q = vec2<f32>(fbm(P * 1.6 + vec2<f32>(t * 0.020, 0.0)), fbm(P * 1.6 + vec2<f32>(5.2, 1.3 - t * 0.015)));
            let r = vec2<f32>(fbm(P * 1.6 + 3.5 * q + vec2<f32>(1.7, 9.2) + t * 0.03), fbm(P * 1.6 + 3.5 * q + vec2<f32>(8.3, 2.8) - t * 0.025));
            let dns = fbm(P * 1.6 + 3.0 * r);
            let k = smoothstep(0.25, 0.95, dns);
            col = mix(c.rgb, v.extra.rgb, clamp(r.x * 1.4 - 0.2, 0.0, 1.0)) * k * k * 2.2;
            col += vec3<f32>(0.9, 0.95, 1.0) * pow(k, 6.0) * 0.6 * length(c.rgb + v.extra.rgb);
        } else {
            // two curtains of light with vertical rays
            for (var layer = 0; layer < 2; layer++) {
                let fl = f32(layer);
                let x = P.x * (0.9 + fl * 0.4) + fl * 7.3;
                // the curtain's lower edge wanders up and down along x and over time
                let wave = (fbm(vec2<f32>(x * 0.8 + t * 0.04, fl * 3.0 + t * 0.02)) - 0.5) * 0.45
                    + 0.05 * sin(x * 2.3 + t * 0.25 + fl);
                let edge_y = 0.36 + 0.14 * fl + wave;
                let dy = edge_y - uv.y; // > 0 above the edge
                // bright lower edge, rays fading upward, nothing below the edge
                let a_edge = smoothstep(-0.045, 0.012, dy) * exp(-max(dy, 0.0) * (7.0 + fl * 4.0));
                let rays = pow(vnoise(vec2<f32>(x * 30.0 + t * 0.5, fl * 11.0 + t * 0.15)), 2.0) * 1.6 + 0.2;
                let fold = 0.35 + 0.65 * pow(0.5 + 0.5 * sin(x * 5.0 + t * 0.3 + fbm(vec2<f32>(x * 1.7, t * 0.08)) * 7.0), 2.0);
                let a = a_edge * rays * fold;
                // top of the curtain shifts toward the second color
                let lc = mix(c.rgb, v.extra.rgb, clamp(dy * 4.0 + fl * 0.5, 0.0, 1.0));
                col += lc * a * (1.2 - fl * 0.4);
            }
        }
        return vec4<f32>(col * v.params.w, 0.0);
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
        var across = exp(-fx * fx * 3.0) * (1.0 - smoothstep(0.85, 1.0, abs(fx)));
        if (v.extra2.x > 0.5) { across = 1.0; }
        // ease the vertical fade so it reads as glow rather than a linear ramp
        let fade = pow(mix(v.extra.x, v.extra.y, uv.y), 2.2);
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
    let style = i32(v.extra2.z + 0.5);
    let amt = v.extra2.w;
    let sx = v.local.x / hs.x;
    if (style == 1) {
        // neon tube: white-hot core, saturated edges
        let core = exp(-sx * sx / 0.10) * amt;
        let body = mix(0.55, 1.0, 1.0 - sx * sx);
        let hot = vec3<f32>(max(c.r, max(c.g, c.b)));
        let col = c.rgb * body * grad * (1.0 + rim) + (hot * 0.9 + c.rgb * 0.4) * core * grad;
        let rgb2 = (col * fill + c.rgb * glow * 1.3) * fade * c.a;
        return vec4<f32>(rgb2, fill * fade * c.a);
    }
    if (style == 2) {
        // glass: see-through body, bright edges, a specular stripe and a soft top highlight
        let edge = smoothstep(-2.6, -0.3, d) * fill;
        let spec = exp(-pow((sx + 0.5) / 0.13, 2.0)) * fill * amt;
        let ty = select(uv.y, 1.0 - uv.y, v.extra.w < 0.0);
        let top = exp(-ty * 9.0) * 0.6 * fill * amt;
        let body_a = 0.30 * fill * grad;
        let col = c.rgb * body_a + c.rgb * edge * 1.6 + vec3<f32>(0.9) * (spec * 0.45 + top * 0.4) + c.rgb * glow;
        return vec4<f32>(col * fade * c.a, (body_a + edge * 0.5) * fade * c.a);
    }
    if (style == 3) {
        // gem: beveled edges lit from the top-left, inner diagonal sheen, a twinkling sparkle
        let bw = clamp(min(hs.x, hs.y) * 0.4, 1.5, 6.0);
        let inside = clamp(-d / bw, 0.0, 1.0);
        let n = normalize(v.local / max(hs - vec2<f32>(bw), vec2<f32>(0.5)) + vec2<f32>(1e-4));
        let facet = 0.75 + 0.55 * dot(-n, normalize(vec2<f32>(-0.5, -0.85)));
        let shade = mix(facet, 1.0, smoothstep(0.0, 1.0, inside));
        let phase = (v.pos.x * 0.6 + v.pos.y) / 900.0 - g.time * 0.18;
        let sheen = 0.9 * amt * smoothstep(0.035, 0.0, abs(fract(phase) - 0.5));
        let sp_pos = vec2<f32>(hs.x * 0.35, -hs.y + min(hs.y, hs.x * 1.2));
        let ds = v.local - sp_pos;
        let tw = max(0.0, sin(g.time * 2.3 + hs.y * 0.05 + v.local.x * 0.0));
        let star = (exp(-abs(ds.x) * 1.2) * exp(-abs(ds.y) * 0.25) + exp(-abs(ds.y) * 1.2) * exp(-abs(ds.x) * 0.25)) * tw * tw * amt;
        let col = c.rgb * (shade * grad + sheen) * fill + c.rgb * glow + vec3<f32>(1.0) * star * 0.8 * fill;
        return vec4<f32>(col * fade * c.a, fill * fade * c.a);
    }
    if (style == 4) {
        // hollow: a bright outline with a faint tinted inside
        let wdt = max(v.extra2.x, 1.6);
        let ring = (1.0 - smoothstep(wdt - 0.7, wdt + 0.7, abs(d + wdt * 0.5))) ;
        let inner = 0.10 * amt * fill;
        let col = c.rgb * (ring * 1.6 * grad + inner) + c.rgb * glow;
        return vec4<f32>(col * fade * c.a, (ring * 0.9 + inner) * fade * c.a);
    }
    let rgb = c.rgb * (fill * (grad * (1.0 + rim * 1.5) + outline) + glow) * fade * c.a;
    return vec4<f32>(rgb, fill * fade * c.a);
}
