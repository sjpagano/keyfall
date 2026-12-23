// One instanced shader draws every 2D element: note bars, keys, glows, particles, rings, background.
// Output is premultiplied alpha into an HDR (rgba16f) scene target. rgb > alpha means "adds light".

struct Globals {
    screen: vec2<f32>,
    time: f32,
    pad: f32,
    tex: vec4<f32>,    // note texture: kind, amount, scale px, speed
    shade: vec4<f32>,  // note shading: bevel, inner glow, approach glow, contact flash
    shade2: vec4<f32>, // approach range px
    vgrad0: vec4<f32>, // screen-height note color: top rgb, on
    vgrad1: vec4<f32>, // bottom rgb (at the keys), note area px
    glowc: vec4<f32>,  // note glow color override, w = on
    rimc: vec4<f32>,   // note outline color override, w = on
    kp: array<vec4<f32>, 4>, // pressed-key gradient stops, back to front; kp[0].w = count
    keys: vec4<f32>,   // x: flat key look
    hands: array<vec4<f32>, 64>, // two hands, see hands.rs (pack)
};

fn maxc(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, max(c.b, 1e-4)));
}

// Pressed-key color at t (0 = back of the key, 1 = front) from the gradient stops.
fn press_grad(t: f32) -> vec3<f32> {
    let n = i32(g.kp[0].w + 0.5);
    if (n <= 1) { return g.kp[0].rgb; }
    let x = clamp(t, 0.0, 1.0) * f32(n - 1);
    let i = min(i32(floor(x)), n - 2);
    return mix(g.kp[i].rgb, g.kp[i + 1].rgb, smoothstep(0.0, 1.0, x - f32(i)));
}
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var glyph_tex: texture_2d<f32>;
@group(0) @binding(2) var glyph_smp: sampler;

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
    if ((vk == 9 || vk == 11 || vk == 12 || vk == 15) && dot(v.extra.xy, v.extra.xy) > 1e-6) {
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
    if (kind == 7) {
        // caustics: soft bright veins like light through rippling water, drifting slowly
        let w = vec2<f32>(fbm3(q * 0.35 + vec2<f32>(0.0, t * 0.25)), fbm3(q * 0.35 + vec2<f32>(4.3, -t * 0.2)));
        let pp = q * 0.8 + w * 3.0;
        let a = abs(sin(pp.x * 1.9 + t * 0.35) + sin(pp.y * 1.3 - t * 0.3 + pp.x * 0.4));
        let vein = pow(1.0 - clamp(a * 0.5, 0.0, 1.0), 5.0);
        let base = 0.8 + 0.22 * fbm3(q * 0.4 + 9.0);
        return vec4<f32>(base, (vec3<f32>(maxc(c)) * 0.3 + c * 0.7) * vein * 0.4);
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

// ---- extra backgrounds -------------------------------------------------------------------------

// Retro perspective grid floor under a striped setting sun. a = sun / glow color, b = grid color.
fn sky_grid(uv: vec2<f32>, ay: f32, pay: f32, aspect: f32, t: f32, a: vec3<f32>, b: vec3<f32>, act: f32) -> vec3<f32> {
    let hz = 0.46; // horizon, in note-area units
    let x = (uv.x - 0.5) * aspect;
    var col = vec3<f32>(0.0);
    if (ay > hz) {
        let dy = ay - hz;
        let z = 0.35 / dy;                    // distance into the screen
        let wx = x * z * 2.2;
        let wz = z * 2.2 + t * 1.6 * (1.0 + act * 0.6);
        let fx = abs(fract(wx) - 0.5);
        let fz = abs(fract(wz) - 0.5);
        // analytic screen-space derivatives (fwidth isn't allowed in this branch)
        let dfx = max(z * 2.2 * aspect / g.screen.x + abs(wx) / dy * pay, 1e-4);
        let dfz = max(2.2 * 0.35 / (dy * dy) * pay, 1e-4);
        let lx = exp(-fx / (dfx * 1.3)) + 0.35 * exp(-fx / (dfx * 6.0));
        let lz = exp(-fz / (dfz * 1.3)) + 0.35 * exp(-fz / (dfz * 6.0));
        let fog = exp(-z * 0.18);
        let lines = max(lx, lz) * fog;
        col = b * lines * 1.6 + b * 0.05 * fog;
        // haze hugging the horizon
        col += a * exp(-dy * 18.0) * 0.6;
    } else {
        let dy = hz - ay;
        // sky: dark at the top, glowing toward the horizon
        col = mix(a * 0.35, b * 0.08, smoothstep(0.0, 0.45, dy)) * exp(-dy * 2.5);
        // sun
        let sr = 0.24;
        let sc = vec2<f32>(0.0, hz - sr * 0.55);
        let x_ay = x * pay * g.screen.y; // x in the same units as ay
        let q = vec2<f32>(x_ay / sr, (ay - sc.y) / sr);
        let rr = length(q);
        let disc = 1.0 - smoothstep(0.97, 1.0, rr);
        let sun_col = mix(a * 1.6 + vec3<f32>(0.25, 0.2, 0.0), b * 1.2, smoothstep(-0.9, 0.9, q.y));
        // horizontal slits through the lower half, scrolling down slowly
        let band = fract(q.y * 5.0 - t * 0.15);
        let gap = smoothstep(0.0, 0.9, q.y) * 0.55;
        let slit = step(gap, band);
        col += sun_col * disc * slit * 0.8;
        col += a * exp(-max(rr - 1.0, 0.0) * 3.5) * 0.3 * (1.0 - disc);
    }
    return col;
}

// Paper: warm fibers and soft blotches. Drawn alpha-blended: it only darkens the background color.
fn sky_paper(P: vec2<f32>, uv: vec2<f32>, k: f32) -> vec4<f32> {
    let fib = fbm3(vec2<f32>(P.x * 90.0, P.y * 22.0)) * 0.5 + fbm3(P * 160.0) * 0.5;
    let blot = fbm(P * 3.0);
    let edge = smoothstep(0.35, 0.75, length((uv - vec2<f32>(0.5)) * vec2<f32>(1.0, 0.8)));
    let a = (fib * 0.07 + blot * 0.06 + edge * 0.14) * k;
    return vec4<f32>(0.0, 0.0, 0.0, clamp(a, 0.0, 0.6));
}

// Hyperspace: star streaks rushing out of a vanishing point; faster while you play.
fn sky_warp(uv: vec2<f32>, ay: f32, aspect: f32, t: f32, a: vec3<f32>, b: vec3<f32>, act: f32) -> vec3<f32> {
    let center = vec2<f32>(0.0, 0.38);
    let p = vec2<f32>((uv.x - 0.5) * aspect, ay * 0.86) - center;
    let r = length(p);
    let ang = atan2(p.y, p.x) / 6.2831853 + 0.5;
    var col = vec3<f32>(0.0);
    for (var l = 0; l < 3; l++) {
        let n = 90.0 + f32(l) * 70.0;
        let cell = floor(ang * n);
        let fa = fract(ang * n) - 0.5;
        let h = hash22(vec2<f32>(cell, f32(l) * 13.0));
        let spd = (0.25 + h.y * 0.6) * (1.0 + act * 1.5);
        let s = fract(h.x + t * spd * 0.35);
        let head = s * s * 1.6;                   // accelerate outward
        let len = 0.02 + s * s * 0.35 * (1.0 + act);
        let along = smoothstep(head - len, head, r) * (1.0 - smoothstep(head, head + 0.01, r));
        let w = 0.06 + r * 0.6;
        let across = exp(-fa * fa / (w * w * 0.02));
        let on = step(0.35, hash2(vec2<f32>(cell * 1.7, f32(l))));
        let tint = mix(a, b, h.y) * 0.6 + vec3<f32>(0.5);
        col += tint * along * across * on * s * 1.4;
    }
    // soft glow at the vanishing point
    col += mix(a, b, 0.5) * exp(-r * 7.0) * 0.5;
    return col;
}

// Underwater: shimmering caustic light (iterated warp), brighter near the surface, with soft rays.
fn sky_caustics(P: vec2<f32>, ay: f32, t: f32, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let tt = t * 0.35 + 23.0;
    var p = P * 4.5 - vec2<f32>(250.0);
    var i = p;
    var c = 1.0;
    let inten = 0.005;
    for (var n = 0; n < 4; n++) {
        let tn = tt * (1.0 - 3.5 / f32(n + 1));
        i = p + vec2<f32>(cos(tn - i.x) + sin(tn + i.y), sin(tn - i.y) + cos(tn + i.x));
        let sx = sin(i.x + tn);
        let sy = cos(i.y + tn);
        let ssx = select(sx, 1e-3, abs(sx) < 1e-3);
        let ssy = select(sy, 1e-3, abs(sy) < 1e-3);
        c += 1.0 / max(length(vec2<f32>(p.x * inten / ssx, p.y * inten / ssy)), 1e-3);
    }
    c /= 4.0;
    c = 1.17 - pow(c, 1.4);
    let caus = min(pow(abs(c), 8.0), 4.0);
    let depth = exp(-ay * 1.6);
    let rays = pow(fbm3(vec2<f32>(P.x * 2.5 + P.y * 0.6 + t * 0.03, t * 0.02)), 3.0) * 2.0 * depth;
    return a * caus * (0.25 + 0.75 * depth) * 0.6 + b * rays * 0.5 + b * depth * 0.08;
}

fn glow_of(d: f32, margin: f32, strength: f32) -> f32 {
    if (margin <= 0.0 || strength <= 0.0) { return 0.0; }
    let x = max(d, 0.0) / margin;
    return exp(-x * 4.0) * (1.0 - smoothstep(0.8, 1.0, x)) * strength;
}

// ---- hands ------------------------------------------------------------------------------------
// Each hand is a set of round bones seen from above, blended into one surface. For a pixel we find
// the height of that surface, the way it faces, and how far the pixel is from its outline.

struct Surf {
    h: f32,         // height, px
    n: vec3<f32>,   // facing
    d: f32,         // distance to the outline, px (negative inside)
    s: f32,         // along the bone, 0..1
    x: f32,         // across it, -1..1
};

fn bone(p: vec2<f32>, a: vec4<f32>, b: vec4<f32>) -> Surf {
    let ab = b.xy - a.xy;
    let l2 = max(dot(ab, ab), 0.01);
    let t = clamp(dot(p - a.xy, ab) / l2, 0.0, 1.0);
    let r = mix(a.w, b.w, t);
    let v = p - (a.xy + ab * t);
    let dist = length(v);
    let q = dist / r;
    var o: Surf;
    let z = mix(a.z, b.z, t);
    if (q < 0.985) {
        let c = sqrt(1.0 - q * q);
        o.h = z + r * c;
        o.n = vec3<f32>(v / r, c);
    } else {
        o.h = z + r * 0.17 - (dist - r * 0.985) * 3.0;
        o.n = vec3<f32>(v / max(dist, 0.001) * 0.985, 0.17);
    }
    o.d = dist - r;
    o.s = t;
    o.x = (v.x * ab.y - v.y * ab.x) / (sqrt(l2) * r);
    return o;
}

// Joins two surfaces, rounding the seam over k px.
fn join(a: Surf, b: Surf, k: f32) -> Surf {
    let w = clamp(0.5 + 0.5 * (b.h - a.h) / k, 0.0, 1.0);
    let e = clamp(0.5 + 0.5 * (a.d - b.d) / k, 0.0, 1.0);
    var o: Surf;
    o.h = mix(a.h, b.h, w) + k * w * (1.0 - w);
    o.n = normalize(mix(a.n, b.n, w));
    o.d = mix(a.d, b.d, e) - k * e * (1.0 - e) * 0.6;
    o.s = select(a.s, b.s, w > 0.5);
    o.x = select(a.x, b.x, w > 0.5);
    return o;
}

fn hand_shadow(p: vec2<f32>, h: i32) -> f32 {
    let mm = g.hands[h + 24].x;
    var lit = 1.0;
    for (var f = 0; f < 5; f++) {
        for (var j = 0; j < 3; j++) {
            lit *= 1.0 - bone_shadow(p, g.hands[h + f * 4 + j], g.hands[h + f * 4 + j + 1], mm);
        }
        if (f > 0) {
            lit *= 1.0 - bone_shadow(p, mix(g.hands[h + 20], g.hands[h + 21], (f32(f) - 1.0) / 3.0), g.hands[h + f * 4], mm);
        }
    }
    lit *= 1.0 - bone_shadow(p, g.hands[h + 20], g.hands[h + 22], mm);
    lit *= 1.0 - bone_shadow(p, g.hands[h + 21], g.hands[h + 23], mm);
    return 1.0 - lit;
}
fn bone_shadow(p: vec2<f32>, a: vec4<f32>, b: vec4<f32>, mm: f32) -> f32 {
    // the light is up and to the left: higher parts throw their shadow further and softer
    let off = vec2<f32>(0.42, 0.5);
    let q = bone(p, vec4<f32>(a.xy + off * a.z, a.z, a.w), vec4<f32>(b.xy + off * b.z, b.z, b.w));
    let blur = 2.0 * mm + 0.38 * max(mix(a.z, b.z, q.s), 0.0);
    return (1.0 - smoothstep(-blur, blur, q.d)) * 0.62;
}

fn hand_color(p: vec2<f32>, h: i32, alpha: f32) -> vec4<f32> {
    let info = g.hands[h + 24];
    let mm = info.x;
    let ghost = info.y > 0.5;
    // arm and the back of the hand
    let wr = g.hands[h + 20];
    let wu = g.hands[h + 21];
    var palm = join(bone(p, wr, g.hands[h + 22]), bone(p, wu, g.hands[h + 23]), 16.0 * mm);
    let arm_d = palm.d;
    for (var f = 1; f < 5; f++) {
        var root = mix(wr, wu, (f32(f) - 1.0) / 3.0);
        root.w = 15.0 * mm;
        var kn = g.hands[h + f * 4];
        palm = join(palm, bone(p, root, kn), 13.0 * mm);
        if (f < 4) {
            // skin between the knuckles
            var k1 = g.hands[h + f * 4];
            var k2 = g.hands[h + f * 4 + 4];
            k1.z -= 6.0 * mm;
            k2.z -= 6.0 * mm;
            k1.w *= 0.86;
            k2.w *= 0.86;
            palm = join(palm, bone(p, k1, k2), 6.0 * mm);
        }
    }
    // the ball of the thumb and the web to the first finger
    let t0 = g.hands[h];
    let t1 = g.hands[h + 1];
    var web = mix(wr, g.hands[h + 4], 0.62);
    web.w = 9.0 * mm;
    web.z -= 7.0 * mm;
    var th = mix(t0, t1, 0.8);
    th.w = 8.0 * mm;
    th.z -= 4.0 * mm;
    palm = join(palm, bone(p, wr, t0), 14.0 * mm);
    palm = join(palm, bone(p, web, th), 16.0 * mm);

    var fd: array<f32, 5>;
    var fz: array<f32, 5>;
    var cur = palm;
    var seg = -1;      // which bone of a finger is on top (0 near the knuckle), -1 = palm or arm
    var fin = -1;
    var light = vec3<f32>(0.0);
    for (var f = 0; f < 5; f++) {
        let b = h + f * 4;
        let s0 = bone(p, g.hands[b], g.hands[b + 1]);
        let s1 = bone(p, g.hands[b + 1], g.hands[b + 2]);
        let s2 = bone(p, g.hands[b + 2], g.hands[b + 3]);
        var o = join(join(s0, s1, 5.0 * mm), s2, 4.0 * mm);
        fd[f] = o.d;
        fz[f] = mix(g.hands[b + 1].z, g.hands[b + 3].z, clamp(s2.s, 0.0, 1.0));
        let k = select(7.0, 11.0, f == 0) * mm;
        let whole = join(palm, o, k);
        // on top of what's there already, with a soft edge
        let up = smoothstep(-1.2, 1.2, whole.h - cur.h) * (1.0 - smoothstep(-0.8, 0.8, whole.d));
        var m: Surf;
        m.h = mix(cur.h, whole.h, up);
        m.n = normalize(mix(cur.n, whole.n, up));
        m.d = min(cur.d, whole.d);
        m.s = cur.s;
        m.x = cur.x;
        if (up > 0.5) {
            m.s = whole.s;
            m.x = whole.x;
            if (o.h > palm.h - 1.0) {
                fin = f;
                seg = 0;
                m.s = s0.s;
                m.x = s0.x;
                if (s1.h > s0.h) { seg = 1; m.s = s1.s; m.x = s1.x; }
                if (s2.h > max(s0.h, s1.h)) { seg = 2; m.s = s2.s; m.x = s2.x; }
            } else {
                fin = -1;
                seg = -1;
            }
        }
        cur = m;
        // the lit key shines on the finger that holds it, and a little on its neighbours
        let gl = g.hands[h + 25 + f];
        let far = length(p - g.hands[b + 3].xy) / mm;
        light += gl.rgb * gl.w * (exp(-far * far / 260.0) + 0.35 * exp(-far / 26.0));
    }
    let cover = (1.0 - smoothstep(-0.8, 0.8, cur.d)) * alpha;
    if (cover <= 0.001) { return vec4<f32>(0.0); }

    // a finger shades what is under it
    var ao = 1.0;
    for (var f = 0; f < 5; f++) {
        if (f == fin) { continue; }
        let over = smoothstep(1.0 * mm, 9.0 * mm, fz[f] - cur.h + 5.0 * mm);
        ao *= 1.0 - 0.5 * over * exp(-max(fd[f], 0.0) / (3.0 * mm));
    }
    var n = cur.n;
    if (ghost) {
        // clear hands: a pale outline, lit from the keys
        let rim = pow(1.0 - n.z, 2.2);
        let tone = vec3<f32>(0.62, 0.72, 1.0);
        let body = 0.16 + 0.55 * rim;
        let c = tone * (0.10 + 0.95 * rim) * ao + light * (0.35 + 0.9 * rim);
        let edge = 1.0 - smoothstep(0.0, 46.0 * mm, p.y - max(wr.y, wu.y) - 40.0 * mm);
        let a = cover * edge;
        return vec4<f32>(c * a, body * a);
    }

    var base = g.hands[h + 30].rgb;
    var gloss = 0.16;
    var tight = 22.0;
    // sleeve
    let sl = g.hands[h + 31];
    let along = dot(p - (wr.xy + wu.xy) * 0.5, normalize(g.hands[h + 22].xy + g.hands[h + 23].xy - wr.xy - wu.xy));
    let cuff = smoothstep(-0.8, 0.8, along - sl.w);
    // skin: redder at the knuckles and fingertips, fine creases over the joints
    var red = 0.0;
    var dark = 1.0;
    if (fin >= 0) {
        let mid = 1.0 - smoothstep(0.5, 1.0, abs(cur.x));
        let b = h + fin * 4 + seg;
        let len = length(g.hands[b + 1].xy - g.hands[b].xy) / mm;
        let near_mm = cur.s * len;        // mm from this bone's near joint
        let to = (1.0 - cur.s) * len;  // and to its far one
        if (seg == 2) { red += 0.5 * exp(-to * to / 60.0); }
        if (seg < 2 && !(fin == 0 && seg == 0)) {
            red += 0.35 * exp(-to * to / 40.0);
            for (var c = 0; c < 3; c++) {
                let y = to - f32(c) * 2.1 + 0.8 * cur.x * cur.x;
                dark *= 1.0 - 0.13 * mid * exp(-y * y / 0.35);
            }
        }
        if (seg > 0) {
            red += 0.35 * exp(-near_mm * near_mm / 40.0);
            let y = near_mm - 2.0;
            dark *= 1.0 - 0.10 * mid * exp(-y * y / 0.35);
        }
        // nail
        if (seg == 2) {
            let nx = cur.x / 0.66;
            let nl = select(11.0, 13.0, fin == 0);
            let ny = (to - 3.0 + 1.6) / (nl * min(1.0, len / 17.0));
            let e = max(abs(ny * 2.0 - 1.0), 0.0);
            let shape = pow(abs(nx), 3.0) + pow(e, 3.0);
            let nail = 1.0 - smoothstep(0.82, 1.0, shape);
            let seam = smoothstep(0.7, 0.95, shape) * (1.0 - smoothstep(1.0, 1.3, shape));
            base = mix(base, mix(base, vec3<f32>(0.92, 0.66, 0.60), 0.45) * 1.06, nail);
            base = mix(base, vec3<f32>(0.86, 0.78, 0.72), nail * smoothstep(0.17, 0.08, ny));
            dark *= 1.0 - 0.28 * seam;
            gloss = mix(gloss, 0.55, nail);
            tight = mix(tight, 60.0, nail);
            red *= 1.0 - nail;
        }
    } else {
        // tendons and knuckles on the back of the hand
        for (var f = 1; f < 5; f++) {
            let kn = g.hands[h + f * 4];
            let v = length(p - kn.xy) / mm;
            red += 0.30 * exp(-v * v / 70.0);
            let root = mix(wr, wu, (f32(f) - 1.0) / 3.0);
            let q = bone(p, kn, root);
            let ridge = exp(-pow(q.x * kn.w / (2.6 * mm), 2.0)) * smoothstep(0.02, 0.2, q.s) * (1.0 - smoothstep(0.45, 0.9, q.s));
            dark *= 1.0 + 0.05 * ridge;
        }
    }
    let mottle = vnoise(p / (7.0 * mm)) - 0.5;
    base *= vec3<f32>(1.0 + 0.05 * mottle, 1.0 + 0.09 * mottle, 1.0 + 0.10 * mottle);
    base *= mix(vec3<f32>(1.0), vec3<f32>(1.06, 0.80, 0.76), clamp(red, 0.0, 1.0));
    let L = normalize(vec3<f32>(-0.42, -0.5, 0.76));
    let ndl = dot(n, L);
    // light passes a little way into skin, red furthest
    let wrap = vec3<f32>(0.46, 0.28, 0.22);
    var diff = max((vec3<f32>(ndl) + wrap) / (1.0 + wrap), vec3<f32>(0.0));
    diff = diff * diff * 0.25 + diff * 0.75;
    let H = normalize(L + vec3<f32>(0.0, 0.0, 1.0));
    let spec = pow(max(dot(n, H), 0.0), tight) * gloss;
    var col = base * dark * (diff * 0.92 + vec3<f32>(0.075, 0.08, 0.10)) + vec3<f32>(spec);
    // cloth
    let rib = 0.5 + 0.5 * sin(p.x / mm * 2.2);
    let band = 1.0 - smoothstep(9.0 * mm, 11.0 * mm, along - sl.w);
    let fold = vnoise(vec2<f32>(p.x / (26.0 * mm), along / (13.0 * mm)));
    let cloth = sl.rgb * (0.25 + 0.95 * max(ndl, 0.0)) * (0.8 + 0.4 * fold) * mix(1.0, 0.75 + 0.35 * rib, band);
    let lip = exp(-max(along - sl.w, 0.0) / (1.5 * mm)) * 0.25;
    col = mix(col * (1.0 - 0.45 * exp(-max(sl.w - along, 0.0) / (4.0 * mm))), cloth * (1.0 + lip), cuff);
    col *= ao;
    // glow from the keys: strongest on edges and undersides
    col += base * light * (0.25 + 1.5 * (1.0 - n.z)) * (1.0 - cuff) + light * pow(1.0 - n.z, 3.0) * 0.35 * (1.0 - cuff);
    // the arm goes off into the dark at the bottom of the picture
    let dim = mix(1.0, 0.35, smoothstep(0.55, 1.0, p.y / g.screen.y));
    return vec4<f32>(col * dim * cover, cover);
}

@fragment
fn fs_main(v: VOut) -> @location(0) vec4<f32> {
    let kind = i32(v.params.z + 0.5);
    let hs = max(v.half_size, vec2<f32>(0.0001));
    let uv = clamp(v.local / hs * 0.5 + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let c = v.color;
    let margin = v.params.y;

    // 14: text glyph from the signed distance atlas. extra.xy = cell origin uv, extra.zw = cell
    // size uv, params.x = antialiasing width in field units, params.w = dark halo for contrast
    if (kind == 14) {
        let f = textureSampleLevel(glyph_tex, glyph_smp, v.extra.xy + uv * v.extra.zw, 0.0).r;
        let aa = max(v.params.x, 0.004);
        let a = smoothstep(0.5 - aa, 0.5 + aa, f) * c.a;
        let halo = smoothstep(0.18, 0.5, f) * v.params.w * c.a;
        return vec4<f32>(c.rgb * a, a + halo * (1.0 - a));
    }

    // 16 / 17: a hand, and its shadow. params.x = which one (its first vec4 in g.hands)
    if (kind == 16) {
        return hand_color(v.pos.xy, i32(v.params.x + 0.5), c.a);
    }
    if (kind == 17) {
        return vec4<f32>(0.0, 0.0, 0.0, hand_shadow(v.pos.xy, i32(v.params.x + 0.5)) * c.a);
    }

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
    // 12: confetti / pixel chip. Rotated by extra.xy; extra.z = tumble (-1..1 squashes the width,
    // the back side is darker); alpha-blended unless extra.w > 0.5 (then it glows additively, square).
    if (kind == 12) {
        let tw = max(abs(v.extra.z), 0.08);
        let q = vec2<f32>(v.local.x / tw, v.local.y);
        let dd = sd_box(q, hs, 0.5);
        let a = (1.0 - smoothstep(-0.6, 0.6, dd * tw)) * c.a;
        if (v.extra.w > 0.5) {
            return vec4<f32>(c.rgb * a, 0.0);
        }
        let shade = select(0.6, 1.0, v.extra.z > 0.0) * (0.85 + 0.15 * v.extra.z * v.extra.z);
        return vec4<f32>(c.rgb * shade * a, a);
    }
    // 13: ink blot: soft irregular dark drop, alpha-blended (c.rgb = ink color, already dark)
    if (kind == 13) {
        let q = v.local / hs;
        let n = vnoise(q * 2.5 + vec2<f32>(v.extra.x * 31.0, v.extra.x * 17.0));
        let rr = length(q) * (0.8 + 0.35 * n);
        let a = (1.0 - smoothstep(0.55, 1.0, rr)) * c.a * (0.75 + 0.25 * smoothstep(1.0, 0.3, rr));
        return vec4<f32>(c.rgb * a, a);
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
        let sky = i32(v.extra2.y + 0.5);
        // keyboard-relative coordinates: ay = 0 at the far edge of the note area, 1 at the keyboard
        let ef = abs(v.extra2.z);
        var ay = uv.y / max(ef, 0.05);
        if (v.extra2.z < 0.0) { ay = (1.0 - uv.y) / max(ef, 0.05); }
        if (sky == 3) { return vec4<f32>(sky_grid(uv, ay, 1.0 / (max(ef, 0.05) * g.screen.y), aspect, t, c.rgb, v.extra.rgb, v.extra2.w) * v.params.w, 0.0); }
        if (sky == 4) { return sky_paper(P, uv, v.params.w); }
        if (sky == 5) { return vec4<f32>(sky_warp(uv, ay, aspect, t, c.rgb, v.extra.rgb, v.extra2.w) * v.params.w, 0.0); }
        if (sky == 6) { return vec4<f32>(sky_caustics(P, ay, t, c.rgb, v.extra.rgb) * v.params.w, 0.0); }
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

    // 15: printed-music ink, alpha-blended, rotated so local +x points along extra.xy.
    // extra.z < 0.5: a box (params.x = corner radius). Otherwise a tie: an arc across the rect that
    // touches the bottom at both ends and the top in the middle, extra.w thick at the middle.
    if (kind == 15) {
        var a = 0.0;
        if (v.extra.z < 0.5) {
            let d = sd_box(v.local, hs, min(v.params.x, min(hs.x, hs.y)));
            a = 1.0 - smoothstep(-0.6, 0.6, d);
        } else {
            let u = clamp(v.local.x / hs.x, -1.0, 1.0);
            let k = 1.0 - u * u;
            let th = max(v.extra.w, 0.8);
            let yc = hs.y - th * 0.5 - (2.0 * hs.y - th) * k;
            let t = mix(th * 0.3, th, sqrt(k));
            let d = max(abs(v.local.y - yc) - t * 0.5, abs(v.local.x) - hs.x);
            a = 1.0 - smoothstep(-0.6, 0.6, d);
        }
        return vec4<f32>(c.rgb * a * c.a, a * c.a);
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
        // t: 0 at the back of the key (under the felt) .. 1 at the front edge
        var t = uv.y;
        if (v.extra.x > 0.5) { t = 1.0 - uv.y; }
        let pressed = v.extra.y;
        let light = v.extra2.rgb;
        // blending happens in linear light, where even a little ivory left in reads as a pastel
        // wash, so the light amount is eased toward a full fill
        let la = 1.0 - pow(1.0 - clamp(v.extra2.w, 0.0, 1.0), 2.5);
        let lmax = max(max(light.r, light.g), max(light.b, 1e-4));
        var ln = light / lmax; // hue of the note light at full brightness
        let sx = v.local.x / hs.x;
        let ex = hs.x - abs(v.local.x); // px to the nearest side edge
        var col = vec3<f32>(0.0);
        // lit color: the note's own hue at a rich, even brightness (not washed out by the ivory)
        var lit = ln * clamp(lmax, 0.55, 1.0) * 0.82;
        let pgrad = g.kp[0].w > 0.5;
        if (pgrad) {
            // custom pressed-key gradient, back to front; softer notes light it less
            let pg = press_grad(t);
            ln = pg / maxc(pg);
            lit = pg * mix(0.5, 1.0, clamp(lmax * 1.3, 0.0, 1.0));
        }
        let flat_look = g.keys.x > 0.5;
        if (kind == 1) {
            // ivory: warm base with very faint lengthwise grain
            let grain = (hash2(vec2<f32>(floor(v.pos.x * 0.5), floor(v.pos.y * 0.06))) - 0.5) * 0.010;
            let base = c.rgb * (1.0 + grain);
            // front lip (the vertical face you see at the front), shrinks when pressed
            let lip = mix(0.05, 0.025, pressed);
            let lip_start = 1.0 - lip;
            let front = smoothstep(lip_start - 0.003, lip_start + 0.003, t);
            // top surface: a long soft falloff of light from the back (the keys sit under the
            // fallboard, so the back is in shade), even light over the middle, slightly cooler
            // toward the front. A pressed key tilts away from the light.
            var top = mix(0.52, 1.0, smoothstep(0.0, 0.42, t)) * (1.0 - 0.05 * smoothstep(0.5, 1.0, t));
            if (flat_look) {
                // even studio light: a bright lip at the very back, then flat with a faint cool falloff
                top = (1.0 + 0.05 * exp(-t * 120.0)) * (1.0 - 0.03 * t);
            }
            top *= 1.0 - 0.14 * pressed * smoothstep(0.1, 1.0, t);
            // satin sheen near the front
            var sheen = 0.03 * exp(-pow((t - 0.82) / 0.08, 2.0)) * (1.0 - pressed * 0.6);
            // rounded long edges: darker right at the gap, a hairline highlight just inside
            var edge = 1.0 - 0.25 * (1.0 - smoothstep(0.0, 2.0, ex));
            var rim = 0.04 * smoothstep(0.7, 1.5, ex) * (1.0 - smoothstep(1.5, 2.8, ex));
            if (flat_look) {
                sheen = 0.0;
                rim = 0.0;
                edge = 1.0 - 0.55 * (1.0 - smoothstep(0.2, 1.6, ex));
            }
            // lip: rounded top edge catches the light, then the face darkens downward
            let lip_t = clamp((t - lip_start) / max(lip, 0.001), 0.0, 1.0);
            let lip_shade = mix(0.8, 0.5, lip_t) + 0.14 * exp(-lip_t * 9.0);
            let shade = mix(top * edge, lip_shade * edge, front);
            // lit key: the whole key fills with the note color, brightest where the note lands
            // and settling toward the front, keeping the key's shape and shading
            let lit_shade = mix(1.15, 0.78, smoothstep(0.0, 0.9, t)) * mix(1.0, edge, 0.8)
                          * mix(1.0, lip_shade / 0.8, front);
            let un = base * shade + vec3<f32>(sheen + rim) * (1.0 - front);
            var on = lit * lit_shade + (vec3<f32>(sheen * 1.5 + rim) + ln * 0.05) * (1.0 - front);
            if (pgrad) {
                // glassy pale edge highlights just inside each side of a lit key
                let gl = exp(-pow((ex - 1.8) / 0.9, 2.0)) * smoothstep(0.15, 0.6, t);
                on += vec3<f32>(0.45, 0.55, 1.0) * gl * 0.55 * (1.0 - front);
            }
            col = mix(un, on, la);
            // a hot core at the back where the note meets the key
            col += mix(ln, vec3<f32>(1.0), 0.35) * la * 0.35 * exp(-t * 9.0) * (1.0 - front);
        } else {
            // ebony lacquer: top face, sloped side bevels, a sloped front, mirror-like highlights
            let bevel_f = mix(0.09, 0.05, pressed);
            let b0 = 1.0 - bevel_f;
            let fb = smoothstep(b0 - 0.02, b0 + 0.01, t);
            let side_w = clamp(hs.x * 0.2, 1.2, 3.5);
            let side = (1.0 - smoothstep(side_w - 0.6, side_w + 0.6, ex)) * (1.0 - fb);
            var k = mix(0.5, 1.0, smoothstep(0.0, 0.75, t)) * (1.0 - 0.15 * pressed * t);
            // lacquer body: lit keys glow in the note color like colored glass
            let body = mix(c.rgb * k, lit * 0.82 * mix(1.15, 0.7, smoothstep(0.0, 0.95, t)), la);
            // reflections: a soft window streak on the top face, a thin ridge where the top
            // meets the bevels, and a soft sheen on the sloped front
            let streak = exp(-pow((sx + 0.22) / 0.18, 2.0)) * smoothstep(0.05, 0.55, t) * (1.0 - smoothstep(0.7, b0, t));
            let ridge = exp(-pow((ex - side_w) / 0.6, 2.0)) * smoothstep(0.1, 0.5, t) * (1.0 - fb);
            let ft = clamp((t - b0) / bevel_f, 0.0, 1.0);
            let front_hi = fb * (0.4 + 0.6 * ft) * (1.0 - 0.6 * smoothstep(0.5, 1.0, abs(sx)));
            let front_edge = exp(-pow((t - b0) / 0.012, 2.0)) * (1.0 - smoothstep(0.6, 1.0, abs(sx)));
            var add = 0.028 * streak + 0.012 * side * (0.4 + 0.6 * t) + 0.022 * ridge + 0.014 * front_hi + 0.02 * front_edge;
            add *= 1.0 - 0.3 * pressed;
            let hl = mix(vec3<f32>(1.0), ln * 0.6 + vec3<f32>(0.4), la) * (1.0 + la * 2.0);
            col = body * (1.0 - 0.3 * side) + vec3<f32>(add) * hl;
            if (flat_look) {
                // matte: darker toward the back, a lit bevel on the left with a crease inside it,
                // a dark right edge, and a front bevel with a fine highlight along its top
                let left = side * step(sx, 0.0);
                let right = side * step(0.0, sx);
                let crease = exp(-pow((ex - side_w) / 0.6, 2.0)) * step(sx, 0.0) * (1.0 - fb);
                let km = mix(0.15, 1.0, smoothstep(0.0, 0.85, t));
                var m = km * (1.0 + 0.75 * left - 0.55 * right - 0.6 * crease);
                let fhi = exp(-pow((t - b0) / 0.007, 2.0));
                m = mix(m, 0.45 + 1.1 * ft * ft, fb) + 1.4 * fhi;
                m *= 1.0 - 0.6 * smoothstep(0.985, 1.0, t);
                col = mix(c.rgb * m, lit * 0.82 * mix(1.15, 0.7, smoothstep(0.0, 0.95, t)) * (1.0 - 0.25 * right), la);
            }
            col += mix(ln, vec3<f32>(1.0), 0.35) * la * 0.3 * exp(-t * 9.0) * (1.0 - fb);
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
        outline = smoothstep(-v.extra2.x - 0.7, -v.extra2.x + 0.7, d) * fill;
    }
    // per-note material: approach heat, procedural texture, 3D bevel, inner glow, contact flash
    var nc = c.rgb;
    var cg = c.rgb; // glow color (no texture)
    var add_l = vec3<f32>(0.0);
    if (v.extra3.w > 0.0) {
        let edge_dist = abs(v.pos.y - v.extra3.w);
        if (g.vgrad0.w > 0.5) {
            // color from height on screen: the note shifts hue as it falls
            let tt = clamp(1.0 - edge_dist / g.vgrad1.w, 0.0, 1.0);
            nc = mix(g.vgrad0.rgb, g.vgrad1.rgb, tt) * (maxc(c.rgb) / maxc(g.vgrad1.rgb));
        }
        if (g.shade.z > 0.0) {
            let ap = g.shade.z * exp(-edge_dist / g.shade2.x);
            let whitened = mix(nc, vec3<f32>(max(nc.r, max(nc.g, nc.b))), 0.55);
            nc = nc * (1.0 + ap * 0.8) + whitened * ap * 0.5;
        }
        cg = nc;
        if (g.glowc.w > 0.5) {
            cg = g.glowc.rgb * (maxc(nc) / maxc(g.glowc.rgb));
        }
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
    if (style == 5) {
        // comet: a blazing round head at the note's start, a tapering tail behind it
        let cy = v.pos.y - v.local.y;            // rect center y
        let anchor = v.extra3.x;
        let dir = select(-1.0, 1.0, cy > anchor); // from head into the tail
        let along = (v.pos.y - anchor) * dir;     // px from the head
        let len = max(abs(cy - anchor) + hs.y, 1.0);
        let k = clamp(along / len, 0.0, 1.0);
        let inside = step(abs(v.local.y), hs.y);
        let hw = max(hs.x * mix(0.85, 0.12, sqrt(k)), 0.6);
        let dx = abs(v.local.x);
        let tail = (1.0 - smoothstep(hw - 0.8, hw + 0.8, dx)) * pow(1.0 - k, 1.6) * inside * step(0.0, along);
        let core = exp(-dx * dx / (hw * hw * 0.12)) * pow(1.0 - k, 2.0) * inside * step(0.0, along);
        let hr = max(hs.x * 1.05, 2.0);
        let hy = anchor + dir * hr * 0.9;
        let hd2 = (v.local.x * v.local.x + (v.pos.y - hy) * (v.pos.y - hy)) / (hr * hr);
        let head = exp(-hd2 * 1.6) * 1.4 + exp(-hd2 * 0.25) * 0.35;
        let white = vec3<f32>(max(c.r, max(c.g, c.b)));
        let col = c.rgb * (tail * 0.9 + head) + (white * 0.8 + c.rgb * 0.3) * (core * 0.8 + exp(-hd2 * 5.0) * 1.2 * v.extra2.w);
        return vec4<f32>(col * fade * c.a, (tail * 0.5 + min(head, 1.0) * 0.6) * fade * c.a);
    }
    if (style == 6) {
        // bubble: see-through capsule with an iridescent rim and a bright highlight
        let rb = min(hs.x, hs.y);
        let db = sd_box(v.local, hs, rb);
        let fb = 1.0 - smoothstep(-0.7, 0.7, db);
        let rimw = max(1.2, rb * 0.22);
        let rim = exp(db / rimw) * fb;
        let ang = atan2(v.local.y, v.local.x) + g.time * 0.6 + v.local.y * 0.02;
        let irid = 0.5 + 0.5 * cos(vec3<f32>(0.0, 2.1, 4.2) + ang * 2.0);
        let rimc = mix(c.rgb, c.rgb * 0.5 + irid * max(c.r, max(c.g, c.b)) * 0.8, 0.5 * v.extra2.w);
        let hl_pos = vec2<f32>(-hs.x * 0.42, -hs.y + rb * 0.75);
        let hd = (v.local - hl_pos) / vec2<f32>(rb * 0.28, rb * 0.42);
        let hl = exp(-dot(hd, hd) * 1.5) * fb * v.extra2.w;
        let body = 0.10 * fb;
        let col = c.rgb * body + rimc * rim * 1.5 + vec3<f32>(1.0) * hl * 0.9 * max(c.r, max(c.g, c.b)) + cg * glow * 0.6;
        return vec4<f32>(col * fade * c.a, (body + rim * 0.5 + hl * 0.4) * fade * c.a);
    }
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
    var body = c.rgb * fill * (grad * (1.0 + rim * 1.5) + outline * (v.extra2.y - 1.0));
    if (g.rimc.w > 0.5) {
        body = mix(body, g.rimc.rgb * v.extra2.y * 0.6 * fill, outline);
    }
    let rgb = (body + cg * glow) * fade * c.a;
    return vec4<f32>(rgb, fill * fade * c.a);
}
