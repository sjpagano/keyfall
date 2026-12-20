// Bloom (bright-pass + mip-chain downsample/upsample), lens streaks, and the final composite.

struct P {
    dir: vec2<f32>,
    threshold: f32,
    knee: f32,
    intensity: f32,
    exposure: f32,
    vignette: f32,
    tonemap: f32,
    texel: vec2<f32>,
    scatter: f32,
    time: f32,
    streaks: f32,
    chromatic: f32,
    grain: f32,
    saturation: f32,
    contrast: f32,
    dither: f32,
    pad2: vec2<f32>,
    tint: vec4<f32>,
    fx: vec4<f32>,     // scanlines, pixel size px, posterize levels, glitch level
    fx2: vec4<f32>,    // duotone amount, unused...
    duo_lo: vec4<f32>,
    duo_hi: vec4<f32>,
    glass: array<vec4<f32>, 6>,   // frosted-glass panels in pixels: x0, y0, x1, y1
    glass_r: array<vec4<f32>, 2>, // corner radii; glass_r[1].z = number of panels
};
@group(0) @binding(0) var ta: texture_2d<f32>;
@group(0) @binding(1) var tb: texture_2d<f32>;
@group(0) @binding(2) var s: sampler;
@group(0) @binding(3) var<uniform> p: P;
@group(0) @binding(4) var tc: texture_2d<f32>;
@group(0) @binding(5) var td: texture_2d<f32>; // light shafts
@group(0) @binding(6) var te: texture_2d<f32>; // lens dirt
@group(0) @binding(7) var tg: texture_2d<f32>; // the scene, small and blurred (glass menus)

// 1 inside the glass menus, 0 outside, antialiased at the rounded edges.
fn glass_mask(px: vec2<f32>) -> f32 {
    let n = i32(p.glass_r[1].z);
    var m = 0.0;
    for (var i = 0; i < 6; i++) {
        if (i >= n) { break; }
        let g = p.glass[i];
        let r = p.glass_r[i / 4][i % 4];
        let c = (g.xy + g.zw) * 0.5;
        let hs = (g.zw - g.xy) * 0.5;
        let q = abs(px - c) - hs + vec2<f32>(r);
        let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
        m = max(m, clamp(0.5 - d, 0.0, 1.0));
    }
    return m;
}

fn G(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(tg, s, uv, 0.0).rgb; }

struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> V {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: V;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

fn A(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(ta, s, uv, 0.0).rgb; }

// Full-res scene -> half-res, soft threshold. Karis average on the 4 taps tames single-pixel fireflies.
@fragment
fn fs_bright(v: V) -> @location(0) vec4<f32> {
    let o = p.texel;
    let a = A(v.uv + vec2<f32>(-o.x, -o.y));
    let b = A(v.uv + vec2<f32>(o.x, -o.y));
    let c = A(v.uv + vec2<f32>(-o.x, o.y));
    let d = A(v.uv + vec2<f32>(o.x, o.y));
    let wa = 1.0 / (1.0 + max(a.r, max(a.g, a.b)));
    let wb = 1.0 / (1.0 + max(b.r, max(b.g, b.b)));
    let wc = 1.0 / (1.0 + max(c.r, max(c.g, c.b)));
    let wd = 1.0 / (1.0 + max(d.r, max(d.g, d.b)));
    var col = (a * wa + b * wb + c * wc + d * wd) / (wa + wb + wc + wd);
    // never let a NaN/inf pixel into the bloom chain (it would smear into big black/white blocks)
    col = select(vec3<f32>(0.0), min(col, vec3<f32>(60000.0)), col == col);
    let br = max(col.r, max(col.g, col.b));
    var soft = clamp(br - p.threshold + p.knee, 0.0, 2.0 * p.knee);
    soft = soft * soft / (4.0 * p.knee + 0.0001);
    let contrib = max(soft, br - p.threshold) / max(br, 0.0001);
    return vec4<f32>(col * contrib, 1.0);
}

// 13-tap downsample (Jimenez, "Next Generation Post Processing in Call of Duty: Advanced Warfare").
@fragment
fn fs_down(v: V) -> @location(0) vec4<f32> {
    let t = p.texel;
    let uv = v.uv;
    let a = A(uv + t * vec2<f32>(-2.0, -2.0));
    let b = A(uv + t * vec2<f32>(0.0, -2.0));
    let c = A(uv + t * vec2<f32>(2.0, -2.0));
    let d = A(uv + t * vec2<f32>(-2.0, 0.0));
    let e = A(uv);
    let f = A(uv + t * vec2<f32>(2.0, 0.0));
    let g = A(uv + t * vec2<f32>(-2.0, 2.0));
    let h = A(uv + t * vec2<f32>(0.0, 2.0));
    let i = A(uv + t * vec2<f32>(2.0, 2.0));
    let j = A(uv + t * vec2<f32>(-1.0, -1.0));
    let k = A(uv + t * vec2<f32>(1.0, -1.0));
    let l = A(uv + t * vec2<f32>(-1.0, 1.0));
    let m = A(uv + t * vec2<f32>(1.0, 1.0));
    var o = e * 0.125;
    o += (a + c + g + i) * 0.03125;
    o += (b + d + f + h) * 0.0625;
    o += (j + k + l + m) * 0.125;
    return vec4<f32>(o, 1.0);
}

// 9-tap tent upsample, added onto the next larger mip (additive blend), weighted by scatter.
@fragment
fn fs_up(v: V) -> @location(0) vec4<f32> {
    let t = p.texel;
    let uv = v.uv;
    var o = A(uv) * 4.0;
    o += (A(uv + vec2<f32>(-t.x, 0.0)) + A(uv + vec2<f32>(t.x, 0.0)) + A(uv + vec2<f32>(0.0, -t.y)) + A(uv + vec2<f32>(0.0, t.y))) * 2.0;
    o += A(uv + vec2<f32>(-t.x, -t.y)) + A(uv + vec2<f32>(t.x, -t.y)) + A(uv + vec2<f32>(-t.x, t.y)) + A(uv + vec2<f32>(t.x, t.y));
    return vec4<f32>(o / 16.0 * p.scatter, 1.0);
}

// Horizontal-only blur for anamorphic lens streaks. dir.x = tap spacing in texels.
@fragment
fn fs_streak(v: V) -> @location(0) vec4<f32> {
    let step = vec2<f32>(p.dir.x * p.texel.x, 0.0);
    var c = A(v.uv) * 0.2;
    var wsum = 0.2;
    for (var i = 1; i < 8; i++) {
        let w = 0.2 * exp(-f32(i) * 0.45);
        c += (A(v.uv + step * f32(i)) + A(v.uv - step * f32(i))) * w;
        wsum += 2.0 * w;
    }
    return vec4<f32>(c / wsum, 1.0);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn to_srgb(x: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}
fn to_linear(x: vec3<f32>) -> vec3<f32> {
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}

// Integer hash (PCG): sin()-based hashes lose precision on GPUs and turn grain/dither into patterns.
fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}
fn hash(q: vec2<f32>) -> f32 {
    let b = bitcast<vec2<u32>>(q);
    return f32(pcg(b.x ^ pcg(b.y)) >> 8u) * (1.0 / 16777216.0);
}

@fragment
fn fs_composite(v: V) -> @location(0) vec4<f32> {
    var c: vec3<f32>;
    let off = v.uv - vec2<f32>(0.5);
    let dims = vec2<f32>(textureDimensions(ta));
    var suv = v.uv;
    // pixelate: sample the scene on a coarse grid
    if (p.fx.y > 1.0) {
        let cell = vec2<f32>(p.fx.y) / dims;
        suv = (floor(v.uv / cell) + vec2<f32>(0.5)) * cell;
    }
    // glitch: random horizontal bands slip sideways and split their colors, for a moment after hits
    var split = 0.0;
    if (p.fx.w > 0.01) {
        let tq = floor(p.time * 24.0);
        let band = floor(v.uv.y * (8.0 + 30.0 * hash(vec2<f32>(tq, 3.0))));
        let h = hash(vec2<f32>(band, tq));
        let on = step(1.0 - 0.35 * min(p.fx.w, 1.5), h);
        suv.x += (hash(vec2<f32>(band, tq + 7.0)) - 0.5) * 0.08 * p.fx.w * on;
        split = (0.004 + 0.01 * on) * p.fx.w;
    }
    if (p.chromatic > 0.0 || split > 0.0) {
        let k = off * dot(off, off) * p.chromatic * 0.014 + vec2<f32>(split, 0.0);
        c = vec3<f32>(A(suv - k).r, A(suv).g, A(suv + k).b);
    } else {
        c = A(suv);
    }
    var bloom = textureSampleLevel(tb, s, v.uv, 0.0).rgb * p.intensity;
    if (p.pad2.x > 0.0) {
        bloom += textureSampleLevel(td, s, v.uv, 0.0).rgb * p.pad2.x;
    }
    if (p.pad2.y > 0.0) {
        // lens dirt lights up where the glow passes over it
        let dirt = textureSampleLevel(te, s, v.uv, 0.0).rgb;
        bloom *= vec3<f32>(1.0) + dirt * p.pad2.y * 3.0;
    }
    // no glow over an opaque overlay panel (the sheet-music strip)
    let unmask = 1.0 - smoothstep(p.fx2.y - p.fx2.w, p.fx2.y, v.uv.y) * (1.0 - smoothstep(p.fx2.z, p.fx2.z + p.fx2.w, v.uv.y));
    bloom *= unmask;
    c += bloom;
    if (p.streaks > 0.0 && unmask > 0.0) {
        let st = textureSampleLevel(tc, s, v.uv, 0.0).rgb;
        let lum = dot(st, vec3<f32>(0.3, 0.5, 0.2));
        c += mix(st, p.tint.rgb * lum, 0.6) * p.streaks * unmask;
    }
    // frosted glass: behind a menu, show the scene heavily blurred
    if (p.glass_r[1].z > 0.5) {
        let gm = glass_mask(v.pos.xy);
        if (gm > 0.0) {
            let t = 2.0 / vec2<f32>(textureDimensions(tg));
            var b = G(v.uv) * 4.0;
            b += (G(v.uv + vec2<f32>(-t.x, 0.0)) + G(v.uv + vec2<f32>(t.x, 0.0)) + G(v.uv + vec2<f32>(0.0, -t.y)) + G(v.uv + vec2<f32>(0.0, t.y))) * 2.0;
            b += G(v.uv + vec2<f32>(-t.x, -t.y)) + G(v.uv + vec2<f32>(t.x, -t.y)) + G(v.uv + vec2<f32>(-t.x, t.y)) + G(v.uv + vec2<f32>(t.x, t.y));
            b = b / 16.0 + bloom * 0.6;
            // frosted glass lifts and saturates what's behind it (and keeps bright notes from glaring)
            let bl = dot(b, vec3<f32>(0.2126, 0.7152, 0.0722));
            b = max(mix(vec3<f32>(bl), b, 1.35), vec3<f32>(0.0));
            b = b / (vec3<f32>(1.0) + b * 0.35) + vec3<f32>(0.012, 0.010, 0.026);
            c = mix(c, b, gm);
        }
    }
    c *= p.exposure;
    if (p.tonemap > 1.5) {
        c = c / (vec3<f32>(1.0) + c);
    } else if (p.tonemap > 0.5) {
        c = aces(c);
    }
    // grade (in linear light; contrast pivots around mid grey)
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = max(mix(vec3<f32>(luma), c, p.saturation), vec3<f32>(0.0));
    if (abs(p.contrast - 1.0) > 0.001) {
        c = 0.18 * pow(c / 0.18, vec3<f32>(p.contrast));
    }
    // duotone: map brightness onto a two-color ramp
    if (p.fx2.x > 0.0) {
        let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
        let duo = mix(p.duo_lo.rgb, p.duo_hi.rgb, smoothstep(0.0, 0.85, sqrt(l)));
        c = mix(c, duo, clamp(p.fx2.x, 0.0, 1.0));
    }
    let d = length(off * vec2<f32>(1.0, 0.85));
    c *= 1.0 - p.vignette * smoothstep(0.3, 0.85, d);
    let px = v.pos.xy;
    // CRT: dark gaps between scanlines and a faint RGB aperture grille
    if (p.fx.x > 0.0) {
        let sl = 0.5 - 0.5 * cos(px.y * 2.0943951);
        let col_i = i32(px.x) % 3;
        var mask = vec3<f32>(0.82);
        if (col_i == 0) { mask.r = 1.0; } else if (col_i == 1) { mask.g = 1.0; } else { mask.b = 1.0; }
        let k = clamp(p.fx.x, 0.0, 1.5);
        c *= mix(vec3<f32>(1.0), mask * (1.0 - 0.55 * sl), k * 0.8) * (1.0 + 0.25 * k);
    }
    if (p.grain > 0.0) {
        let n = hash(px + vec2<f32>(fract(p.time * 7.13) * 97.0, fract(p.time * 3.71) * 61.0)) - 0.5;
        let w = sqrt(clamp(luma, 0.0, 1.0)) * (1.0 - clamp(luma, 0.0, 1.0)) * 4.0 + 0.15;
        c += vec3<f32>(n * p.grain * 0.06 * w);
    }
    if (p.fx.z >= 2.0) {
        // posterize to a few levels per channel with a 4x4 ordered dither (retro)
        let ip = vec2<i32>(floor(px / max(p.fx.y, 1.0)));
        let bi = (ip.x & 3) + (ip.y & 3) * 4;
        var bayer = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
        let bd = (bayer[bi] + 0.5) / 16.0 - 0.5;
        let L = p.fx.z - 1.0;
        let e0 = to_srgb(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
        let q = clamp(floor(e0 * L + 0.5 + bd), vec3<f32>(0.0), vec3<f32>(L)) / L;
        return vec4<f32>(to_linear(q), 1.0);
    }
    // triangular dither against banding in dark gradients and smoke
    let dn = hash(px * 1.37 + vec2<f32>(p.time, 0.0)) + hash(px * 0.71 + vec2<f32>(0.0, p.time)) - 1.0;
    // dither in sRGB space (the swapchain encodes our linear output)
    var e = to_srgb(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))) + vec3<f32>(dn * p.dither);
    c = to_linear(clamp(e, vec3<f32>(0.0), vec3<f32>(1.0)));
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// Light shafts (screen-space volumetric light scattering, GPU Gems 3 ch. 13): march from each
// pixel toward the light, summing the blurred bright-pass with exponential decay.
// dir = light position (uv), scatter = ray length 0..1, intensity = overall gain.
const SHAFT_STEPS: i32 = 28;
@fragment
fn fs_shafts(v: V) -> @location(0) vec4<f32> {
    let to_light = p.dir - v.uv;
    let delta = to_light * (p.scatter * 0.9 / f32(SHAFT_STEPS));
    // interleaved gradient noise jitters the start to hide step banding
    let ign = fract(52.9829189 * fract(dot(v.pos.xy, vec2<f32>(0.06711056, 0.00583715))));
    var uv = v.uv + delta * ign;
    var acc = vec3<f32>(0.0);
    var w = 1.0;
    let decay = mix(0.90, 0.985, p.scatter);
    for (var i = 0; i < SHAFT_STEPS; i++) {
        uv += delta;
        acc += A(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0))) * w;
        w *= decay;
    }
    return vec4<f32>(acc * (p.intensity / f32(SHAFT_STEPS)), 1.0);
}

// Background picture: picture uv = screen uv * dir + texel ("cover" fit, or a tutorial video lined
// up with the keyboard). Outside the picture is black. intensity = brightness.
@fragment
fn fs_image(v: V) -> @location(0) vec4<f32> {
    let uv = v.uv * p.dir + p.texel;
    let c = textureSampleLevel(ta, s, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
    let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    return vec4<f32>(select(vec3<f32>(0.0), c * p.intensity, inside), 1.0);
}
