// One instanced shader draws every 2D element: note bars, keys, glows, particles, rings, background.
// Output is premultiplied alpha into an HDR (rgba16f) scene target. rgb > alpha means "adds light".

struct Globals {
    screen: vec2<f32>,
    time: f32,
    pad: f32,
    tex: vec4<f32>,    // note texture: kind, amount, scale px, speed
    shade: vec4<f32>,  // note shading: bevel, inner glow, approach glow, contact flash
    shade2: vec4<f32>, // approach range px
};
@group(0) @binding(0) var<uniform> g: Globals;

struct VIn {
    @builtin(vertex_index) vi: u32,
    @location(0) rect: vec4<f32>,   // x, y, w, h in pixels
    @location(1) color: vec4<f32>,  // linear rgb (HDR allowed), alpha
    @location(2) params: vec4<f32>, // corner radius / thickness, glow margin px, kind, glow strength
    @location(3) extra: vec4<f32>,  // kind-specific
    @location(4) extra2: vec4<f32>, // kind-specific
    @location(5) extra3: vec4<f32>, // notes: anchor y px, seed, sounding, keyboard edge y px
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) extra: vec4<f32>,
    @location(5) extra2: vec4<f32>,
    @location(6) extra3: vec4<f32>,
};

@vertex
fn vs_main(v: VIn) -> VOut {
    let corner = vec2<f32>(f32(v.vi & 1u), f32((v.vi >> 1u) & 1u));
    let half_size = v.rect.zw * 0.5;
    let margin = v.params.y;
    let local = (corner * 2.0 - 1.0) * (half_size + vec2<f32>(margin));
    var p = v.rect.xy + half_size + local;
    let vk = i32(v.params.z + 0.5);
    if ((vk == 9 || vk == 11) && dot(v.extra.xy, v.extra.xy) > 1e-6) {
        // streak / star: rotate so local +x points along extra.xy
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
    o.extra3 = v.extra3;
    return o;
}

fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Integer hash (PCG). sin()-based hashes break up into blocky patterns on many GPUs because
// sin() loses precision for large arguments, so everything random goes through this instead.
fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}
fn hash2(q: vec2<f32>) -> f32 {
    let b = bitcast<vec2<u32>>(q + vec2<f32>(0.0)); // + 0.0 folds -0.0 into 0.0
    return f32(pcg(b.x ^ pcg(b.y)) >> 8u) * (1.0 / 16777216.0);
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

fn hash22(q: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(hash2(q), hash2(q + vec2<f32>(19.19, 7.73)));
}
// cheaper 3-octave fbm for note textures
fn fbm3(x0: vec2<f32>) -> f32 {
    var x = x0;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 3; i++) {
        v += a * vnoise(x);
        x = vec2<f32>(x.x * 1.6 + x.y * 1.2, -x.x * 1.2 + x.y * 1.6) + vec2<f32>(3.1, 1.7);
        a *= 0.5;
    }
    return v / 0.875;
}
// Worley / Voronoi: (distance to nearest point, to second nearest, id hash of nearest cell)
fn voronoi(x: vec2<f32>, t: f32) -> vec3<f32> {
    let i = floor(x);
    let f = fract(x);
    var f1 = 8.0;
    var f2 = 8.0;
    var id = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var k = -1; k <= 1; k++) {
            let o = vec2<f32>(f32(k), f32(j));
            let h = hash22(i + o);
            let pt = o + vec2<f32>(0.5) + 0.42 * sin(t * 0.6 + 6.2831 * h);
            let dd = length(pt - f);
            if (dd < f1) {
                f2 = f1;
                f1 = dd;
                id = hash2(i + o + vec2<f32>(3.7, 1.3));
            } else if (dd < f2) {
                f2 = dd;
            }
        }
    }
    return vec3<f32>(f1, f2, id);
}

// Procedural pattern inside a note. q = note-space coordinate in pattern cells.
// Returns (multiplier for the body color, added white-ish light) packed as vec4(mul, add.rgb).
fn note_texture(kind: i32, q: vec2<f32>, t: f32, c: vec3<f32>) -> vec4<f32> {
    let hot = vec3<f32>(max(c.r, max(c.g, c.b))) * 0.6 + c * 0.4;
    if (kind == 1) {
        // facets: crystal cells, each tilted a different way so it catches the light differently,
        // with fine bright seams and the occasional glint
        let vo = voronoi(q * 1.25, t * 0.5);
        let seam = 1.0 - smoothstep(0.0, 0.06, vo.y - vo.x);
        let a = vo.z * 6.2831;
        let tilt = vec2<f32>(cos(a), sin(a));
        let facet = 0.35 + 0.95 * max(dot(tilt, normalize(vec2<f32>(-0.6, -0.8))), 0.0) + 0.25 * fract(vo.z * 7.0);
        let glint = pow(max(0.0, sin(t * 1.7 + vo.z * 40.0)), 30.0);
        return vec4<f32>(facet, hot * (seam * 0.7 + glint * 1.1 * facet));
    }
    if (kind == 2) {
        // plasma: domain-warped noise flowing along the note, dark channels and white-hot filaments
        let pp = q * 0.5;
        let r = vec2<f32>(fbm3(pp + vec2<f32>(0.0, t * 0.55)), fbm3(pp + vec2<f32>(5.2, 1.3 - t * 0.4)));
        let n = fbm3(pp * 1.3 + 3.0 * r + vec2<f32>(t * 0.1, 0.0));
        let m = smoothstep(0.2, 0.85, n);
        let fil = pow(1.0 - abs(r.x - r.y) * 2.0, 8.0);
        return vec4<f32>(0.12 + 1.45 * m * m, hot * (smoothstep(0.6, 0.9, n) * 1.1 + max(fil, 0.0) * 0.5 * m));
    }
    if (kind == 3) {
        // marble: layered wavy veins over soft clouds
        let n = fbm3(q * 0.45 + vec2<f32>(0.0, t * 0.05));
        let n2 = fbm3(q * 1.1 + 4.0);
        let w = sin(q.x * 2.2 + q.y * 0.9 + n * 9.0);
        let w2 = sin(q.x * -1.4 + q.y * 1.7 + n2 * 7.0 + 1.3);
        let vein = pow(1.0 - abs(w), 14.0) + 0.5 * pow(1.0 - abs(w2), 20.0);
        let cloud = 0.55 + 0.7 * fbm3(q * 0.7 + 11.0);
        return vec4<f32>(cloud * (1.0 - min(vein, 1.0) * 0.3), hot * vein * 0.85);
    }
    if (kind == 4) {
        // frost: ridged-noise ice crystals, a pale haze, and tiny glinting points
        let r1 = 1.0 - abs(vnoise(q * 1.6) * 2.0 - 1.0);
        let r2 = 1.0 - abs(vnoise(q * 3.9 + 7.0) * 2.0 - 1.0);
        let cr = pow(r1 * r2, 5.0);
        let haze = fbm3(q * 0.6);
        let g = q * 2.5;
        let cid = floor(g);
        let h = hash22(cid);
        let dd = fract(g) - (vec2<f32>(0.25) + 0.5 * h);
        let on = step(0.7, hash2(cid + 3.0));
        let sp = exp(-dot(dd, dd) * 300.0) * on * (0.5 + 0.5 * sin(t * 3.0 + h.x * 30.0));
        let ice = vec3<f32>(0.78, 0.92, 1.0) * max(c.r, max(c.g, c.b));
        return vec4<f32>(0.5 + 0.55 * haze, ice * (cr * 1.4 + sp * 2.5 + haze * 0.12));
    }
    if (kind == 5) {
        // silk: fine anisotropic threads with broad sheen bands drifting along the note
        let n = fbm3(vec2<f32>(q.x * 0.5, q.y * 0.12 + t * 0.12));
        let band = 0.5 + 0.5 * sin(q.y * 0.5 + q.x * 0.8 + n * 6.0 - t * 1.0);
        let sheen = pow(band, 5.0);
        let threads = 0.9 + 0.1 * sin(q.x * 14.0 + n * 4.0);
        return vec4<f32>((0.55 + 0.6 * band) * threads, hot * sheen * 0.75);
    }
    if (kind == 6) {
        // stardust: sparse twinkling points with tiny cross flares
        var add = 0.0;
        for (var l = 0; l < 2; l++) {
            let sc = 1.4 + f32(l) * 1.3;
            let g = q * sc + f32(l) * 17.0;
            let cid = floor(g);
            let h = hash22(cid);
            let pos = vec2<f32>(0.2) + 0.6 * h;
            let dd = fract(g) - pos;
            let tw = 0.5 + 0.5 * sin(t * (2.0 + h.x * 4.0) + h.y * 40.0);
            let on = step(0.45, hash2(cid + 5.0));
            let core = exp(-dot(dd, dd) * 220.0);
            let cross = exp(-abs(dd.x) * 60.0) * exp(-abs(dd.y) * 9.0) + exp(-abs(dd.y) * 60.0) * exp(-abs(dd.x) * 9.0);
            add += (core * 2.2 + cross * 0.8) * tw * tw * on;
        }
        let neb = fbm3(q * 0.3 + vec2<f32>(0.0, t * 0.05));
        return vec4<f32>(0.6 + 0.6 * neb, (vec3<f32>(1.0) * 0.7 + c * 0.3) * add);
    }
    return vec4<f32>(1.0, 0.0, 0.0, 0.0);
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
    // 11: star glint / lens flare. rect = bounding square, extra.xy = rotation, extra.z = diagonal spikes 0..1
    if (kind == 11) {
        let q = v.local / hs;
        let ax = abs(q.x);
        let ay = abs(q.y);
        let lw = max(0.6, hs.x * 0.018);
        let cw = max(1.1, hs.x * 0.07);
        let rr = dot(v.local, v.local);
        let core = exp(-rr / (cw * cw)) * 1.6 + exp(-rr / (cw * cw * 9.0)) * 0.35;
        let spike = exp(-abs(v.local.y) / lw) * pow(max(1.0 - ax, 0.0), 2.5) + exp(-abs(v.local.x) / lw) * pow(max(1.0 - ay, 0.0), 2.5);
        let ld = v.local * 0.70710678;
        let pd = vec2<f32>(ld.x + ld.y, ld.x - ld.y);
        let qd = pd / hs;
        let spike2 = (exp(-abs(pd.y) / lw) * pow(max(1.0 - abs(qd.x) * 1.7, 0.0), 2.5)
            + exp(-abs(pd.x) / lw) * pow(max(1.0 - abs(qd.y) * 1.7, 0.0), 2.5)) * 0.45 * v.extra.z;
        let a = (core + spike + spike2) * c.a;
        let whitec = vec3<f32>(max(c.r, max(c.g, c.b)));
        return vec4<f32>(mix(c.rgb, whitec, clamp(core * 0.4, 0.0, 0.6)) * a, 0.0);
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
    // per-note material: approach heat, procedural texture, 3D bevel, inner glow, contact flash
    var nc = c.rgb;
    var cg = c.rgb; // glow color (no texture)
    var add_l = vec3<f32>(0.0);
    if (v.extra3.w > 0.0) {
        let edge_dist = abs(v.pos.y - v.extra3.w);
        if (g.shade.z > 0.0) {
            let ap = g.shade.z * exp(-edge_dist / g.shade2.x);
            let whitened = mix(nc, vec3<f32>(max(nc.r, max(nc.g, nc.b))), 0.55);
            nc = nc * (1.0 + ap * 0.8) + whitened * ap * 0.5;
        }
        cg = nc;
        if (g.tex.x > 0.5) {
            let q = vec2<f32>(v.local.x, v.pos.y - v.extra3.x) / g.tex.z + vec2<f32>(v.extra3.y * 61.0, v.extra3.y * 17.0);
            let tx = note_texture(i32(g.tex.x + 0.5), q, g.time * g.tex.w + v.extra3.y * 10.0, nc);
            nc = nc * mix(1.0, tx.x, g.tex.y);
            add_l += tx.yzw * g.tex.y;
        }
        if (g.shade.x > 0.0) {
            // rounded bevel: quarter-circle height profile from the SDF, lit from the upper left
            let e = 0.5;
            let gx = sd_box(v.local + vec2<f32>(e, 0.0), hs, r) - sd_box(v.local - vec2<f32>(e, 0.0), hs, r);
            let gy = sd_box(v.local + vec2<f32>(0.0, e), hs, r) - sd_box(v.local - vec2<f32>(0.0, e), hs, r);
            let gr = normalize(vec2<f32>(gx, gy) + vec2<f32>(1e-5));
            let bw = clamp(min(hs.x, hs.y) * 0.85, 2.0, 16.0);
            let u = 1.0 - clamp(-d / bw, 0.0, 1.0);
            let slope = u / sqrt(max(1.0 - u * u, 0.03));
            let n = normalize(vec3<f32>(gr * slope, 1.0));
            let L = normalize(vec3<f32>(-0.5, -0.75, 0.6));
            let H = normalize(L + vec3<f32>(0.0, 0.0, 1.0));
            let diff = max(dot(n, L), 0.0);
            let spec = pow(max(dot(n, H), 0.0), 40.0);
            let fres = pow(1.0 - n.z, 3.0);
            let b = g.shade.x;
            nc = nc * mix(1.0, 0.42 + 0.8 * diff, min(b, 1.0));
            add_l += (vec3<f32>(0.85) + nc * 0.25) * spec * 1.3 * b + nc * fres * 0.6 * b;
        }
        if (g.shade.y > 0.0) {
            let w = clamp(min(hs.x, hs.y) * 0.5, 2.0, 10.0);
            add_l += nc * exp(min(d, 0.0) / w) * g.shade.y * 0.9;
        }
        if (g.shade.w > 0.0 && v.extra3.z > 0.0) {
            let cf = g.shade.w * v.extra3.z * exp(-edge_dist / 9.0);
            add_l += (vec3<f32>(0.8) + nc * 0.6) * cf * 1.4;
        }
    }
    var o = note_body(v, vec4<f32>(nc, c.a), d, fill, fade, rim, glow, grad, outline, hs, uv, cg);
    return vec4<f32>(o.rgb + add_l * fill * fade * c.a, o.a);
}

// The note's material style (solid, neon, glass, gem, hollow).
fn note_body(v: VOut, c: vec4<f32>, d: f32, fill: f32, fade: f32, rim: f32, glow: f32, grad: f32, outline: f32, hs: vec2<f32>, uv: vec2<f32>, cg: vec3<f32>) -> vec4<f32> {
    let style = i32(v.extra2.z + 0.5);
    let amt = v.extra2.w;
    let sx = v.local.x / hs.x;
    if (style == 1) {
        // neon tube: white-hot core, saturated edges
        let core = exp(-sx * sx / 0.10) * amt;
        let body = mix(0.55, 1.0, 1.0 - sx * sx);
        let hot = vec3<f32>(max(c.r, max(c.g, c.b)));
        let col = c.rgb * body * grad * (1.0 + rim) + (hot * 0.9 + c.rgb * 0.4) * core * grad;
        let rgb2 = (col * fill + cg * glow * 1.3) * fade * c.a;
        return vec4<f32>(rgb2, fill * fade * c.a);
    }
    if (style == 2) {
        // glass: see-through body, bright edges, a specular stripe and a soft top highlight
        let edge = smoothstep(-2.6, -0.3, d) * fill;
        let spec = exp(-pow((sx + 0.5) / 0.13, 2.0)) * fill * amt;
        let ty = select(uv.y, 1.0 - uv.y, v.extra.w < 0.0);
        let top = exp(-ty * 9.0) * 0.6 * fill * amt;
        let body_a = 0.30 * fill * grad;
        let col = c.rgb * body_a + c.rgb * edge * 1.6 + vec3<f32>(0.9) * (spec * 0.45 + top * 0.4) + cg * glow;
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
        let col = c.rgb * (shade * grad + sheen) * fill + cg * glow + vec3<f32>(1.0) * star * 0.8 * fill;
        return vec4<f32>(col * fade * c.a, fill * fade * c.a);
    }
    if (style == 4) {
        // hollow: a bright outline with a faint tinted inside
        let wdt = max(v.extra2.x, 1.6);
        let ring = (1.0 - smoothstep(wdt - 0.7, wdt + 0.7, abs(d + wdt * 0.5))) ;
        let inner = 0.10 * amt * fill;
        let col = c.rgb * (ring * 1.6 * grad + inner) + cg * glow;
        return vec4<f32>(col * fade * c.a, (ring * 0.9 + inner) * fade * c.a);
    }
    let rgb = (c.rgb * fill * (grad * (1.0 + rim * 1.5) + outline) + cg * glow) * fade * c.a;
    return vec4<f32>(rgb, fill * fade * c.a);
}
