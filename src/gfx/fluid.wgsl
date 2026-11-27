// 2D stable-fluids smoke (Stam / Harris GPU Gems ch. 38), all fragment passes.
// Velocity is stored in sim texels per second, y pointing down like the screen.

struct FP {
    texel: vec2<f32>,      // 1 / sim size
    dt: f32,
    vel_keep: f32,         // per-step velocity multiplier
    dye_keep: f32,         // per-step dye multiplier
    swirl: f32,            // vorticity confinement strength
    p_keep: f32,           // pressure warm start multiplier
    intensity: f32,        // display brightness
    screen: vec2<f32>,     // px
    shading: f32,          // volumetric lighting 0..1
    light_dir: f32,        // +1: light (keyboard) is below, -1: above
};
@group(0) @binding(0) var ta: texture_2d<f32>;
@group(0) @binding(1) var tb: texture_2d<f32>;
@group(0) @binding(2) var s: sampler;
@group(0) @binding(3) var<uniform> p: FP;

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

fn A(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(ta, s, uv, 0.0); }
fn B(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(tb, s, uv, 0.0); }

// Velocity that is zero at the borders (no-slip box), so smoke doesn't stick to the edges.
fn vel_at(uv: vec2<f32>) -> vec2<f32> {
    let e = p.texel * 0.5;
    if (uv.x < e.x || uv.y < e.y || uv.x > 1.0 - e.x || uv.y > 1.0 - e.y) { return vec2<f32>(0.0); }
    return A(uv).xy;
}

@fragment
fn fs_curl(v: V) -> @location(0) vec4<f32> {
    let dx = vec2<f32>(p.texel.x, 0.0);
    let dy = vec2<f32>(0.0, p.texel.y);
    let dvdx = (vel_at(v.uv + dx).y - vel_at(v.uv - dx).y) * 0.5;
    let dudy = (vel_at(v.uv + dy).x - vel_at(v.uv - dy).x) * 0.5;
    return vec4<f32>(dvdx - dudy, 0.0, 0.0, 1.0);
}

// ta = velocity, tb = curl
@fragment
fn fs_vorticity(v: V) -> @location(0) vec4<f32> {
    let dx = vec2<f32>(p.texel.x, 0.0);
    let dy = vec2<f32>(0.0, p.texel.y);
    let w = B(v.uv).x;
    var n = vec2<f32>(abs(B(v.uv + dx).x) - abs(B(v.uv - dx).x), abs(B(v.uv + dy).x) - abs(B(v.uv - dy).x)) * 0.5;
    n = n / (length(n) + 1e-4);
    let f = p.swirl * vec2<f32>(n.y * w, -n.x * w);
    var vel = A(v.uv).xy + f * p.dt;
    vel = clamp(vel, vec2<f32>(-2000.0), vec2<f32>(2000.0));
    return vec4<f32>(vel, 0.0, 1.0);
}

@fragment
fn fs_divergence(v: V) -> @location(0) vec4<f32> {
    let dx = vec2<f32>(p.texel.x, 0.0);
    let dy = vec2<f32>(0.0, p.texel.y);
    let d = (vel_at(v.uv + dx).x - vel_at(v.uv - dx).x + vel_at(v.uv + dy).y - vel_at(v.uv - dy).y) * 0.5;
    return vec4<f32>(d, 0.0, 0.0, 1.0);
}

// ta = pressure
@fragment
fn fs_pscale(v: V) -> @location(0) vec4<f32> {
    return vec4<f32>(A(v.uv).x * p.p_keep, 0.0, 0.0, 1.0);
}

// ta = pressure, tb = divergence
@fragment
fn fs_jacobi(v: V) -> @location(0) vec4<f32> {
    let dx = vec2<f32>(p.texel.x, 0.0);
    let dy = vec2<f32>(0.0, p.texel.y);
    let s4 = A(v.uv + dx).x + A(v.uv - dx).x + A(v.uv + dy).x + A(v.uv - dy).x;
    return vec4<f32>((s4 - B(v.uv).x) * 0.25, 0.0, 0.0, 1.0);
}

// ta = velocity, tb = pressure
@fragment
fn fs_gradsub(v: V) -> @location(0) vec4<f32> {
    let dx = vec2<f32>(p.texel.x, 0.0);
    let dy = vec2<f32>(0.0, p.texel.y);
    let g = vec2<f32>(B(v.uv + dx).x - B(v.uv - dx).x, B(v.uv + dy).x - B(v.uv - dy).x) * 0.5;
    return vec4<f32>(A(v.uv).xy - g, 0.0, 1.0);
}

// ta = velocity (advected and advecting)
@fragment
fn fs_advect_vel(v: V) -> @location(0) vec4<f32> {
    let back = v.uv - p.dt * A(v.uv).xy * p.texel;
    return vec4<f32>(vel_at(back) * p.vel_keep, 0.0, 1.0);
}

// ta = dye, tb = velocity
@fragment
fn fs_advect_dye(v: V) -> @location(0) vec4<f32> {
    let back = v.uv - p.dt * B(v.uv).xy * p.texel;
    let d = A(back).rgb * p.dye_keep;
    return vec4<f32>(max(d - vec3<f32>(0.0004), vec3<f32>(0.0)), 1.0);
}

// Display: ta = dye. Additive into the HDR scene.
@fragment
fn fs_show(v: V) -> @location(0) vec4<f32> {
    let d = A(v.uv).rgb;
    if (p.shading <= 0.0) {
        // soft shoulder so dense smoke saturates instead of blowing out
        let c = d / (vec3<f32>(1.0) + 0.35 * d);
        return vec4<f32>(c * p.intensity, 0.0);
    }
    // Volumetric look: the smoke glows with its own color, is lit from the keyboard side, and
    // shadows itself (Beer-Lambert transmittance marched toward the light).
    let t = p.texel;
    let dens = dot(d, vec3<f32>(0.333));
    let dl = dot(A(v.uv - vec2<f32>(t.x * 1.5, 0.0)).rgb, vec3<f32>(0.333));
    let dr = dot(A(v.uv + vec2<f32>(t.x * 1.5, 0.0)).rgb, vec3<f32>(0.333));
    let du = dot(A(v.uv - vec2<f32>(0.0, t.y * 1.5)).rgb, vec3<f32>(0.333));
    let dd = dot(A(v.uv + vec2<f32>(0.0, t.y * 1.5)).rgb, vec3<f32>(0.333));
    // surface normal of the density field (x right, y down, z toward the viewer)
    let g = vec2<f32>(dr - dl, dd - du) / (dens + 0.08);
    let n = normalize(vec3<f32>(-g * 1.6, 1.0));
    let L = normalize(vec3<f32>(0.25, p.light_dir, 0.55));
    let diff = max(dot(n, L), 0.0);
    // optical depth toward the light
    var tau = 0.0;
    for (var i = 1; i <= 6; i++) {
        let o = vec2<f32>(0.25, p.light_dir) * t * (f32(i) * f32(i) * 1.1 + 1.0);
        tau += dot(A(v.uv + o).rgb, vec3<f32>(0.333));
    }
    let trans = exp(-tau * 0.55);
    // edges facing the light catch a bright silver lining
    let rim = pow(1.0 - n.z, 2.0) * max(dot(normalize(n.xy + vec2<f32>(1e-4)), L.xy), 0.0);
    let lit = 0.30 + 1.15 * diff * mix(1.0, trans, 0.85) + rim * 0.9 * trans;
    let shaded = d * mix(1.0, lit, p.shading);
    // denser cores read as thicker, slightly deeper colored smoke
    let deep = mix(shaded, shaded * shaded / (dens + 0.02) * 0.9, 0.25 * p.shading);
    let c = deep / (vec3<f32>(1.0) + 0.35 * deep);
    return vec4<f32>(c * p.intensity, 0.0);
}

// Ink display: the dye absorbs light instead of emitting it. Output is the absorbed fraction per
// channel; the blend multiplies the scene by (1 - output). Ink is darkest in the colors the note
// isn't, so a blue note leaves blue-black ink.
@fragment
fn fs_show_ink(v: V) -> @location(0) vec4<f32> {
    let d = A(v.uv).rgb * p.intensity;
    let dens = dot(d, vec3<f32>(0.333));
    let hue = d / max(max(d.r, max(d.g, d.b)), 1e-4);
    let k = dens * 2.2;
    // slightly darker, sharper edges where the ink thins out (like pigment collecting at a rim)
    let t = p.texel;
    let nb = dot(A(v.uv + vec2<f32>(t.x * 2.0, 0.0)).rgb + A(v.uv - vec2<f32>(t.x * 2.0, 0.0)).rgb
        + A(v.uv + vec2<f32>(0.0, t.y * 2.0)).rgb + A(v.uv - vec2<f32>(0.0, t.y * 2.0)).rgb, vec3<f32>(0.0833)) * p.intensity;
    let edge = clamp(abs(nb - dens) * 4.0, 0.0, 0.6);
    let absorb = vec3<f32>(1.0) - exp(-(k + edge * k) * (vec3<f32>(1.25) - hue * 0.75));
    return vec4<f32>(clamp(absorb, vec3<f32>(0.0), vec3<f32>(0.97)), 0.0);
}

// ---- splats: instanced gaussians added into velocity or dye
struct SIn {
    @builtin(vertex_index) vi: u32,
    @location(0) pos_r: vec4<f32>,  // x, y px, radius x px, radius y px
    @location(1) value: vec4<f32>,
};
struct SOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) value: vec4<f32>,
};

@vertex
fn vs_splat(v: SIn) -> SOut {
    let corner = vec2<f32>(f32(v.vi & 1u), f32((v.vi >> 1u) & 1u)) * 2.0 - 1.0;
    let r = v.pos_r.zw * 2.5;
    let px = v.pos_r.xy + corner * r;
    var o: SOut;
    o.pos = vec4<f32>(px.x / p.screen.x * 2.0 - 1.0, 1.0 - px.y / p.screen.y * 2.0, 0.0, 1.0);
    o.local = corner * 2.5;
    o.value = v.value;
    return o;
}

@fragment
fn fs_splat(v: SOut) -> @location(0) vec4<f32> {
    let g = exp(-dot(v.local, v.local));
    return vec4<f32>(v.value.rgb * g, 0.0);
}

// "relax toward" splat for velocity: alpha-blended, value.rgb = target, value.a = strength
@fragment
fn fs_splat_set(v: SOut) -> @location(0) vec4<f32> {
    let g = exp(-dot(v.local, v.local));
    return vec4<f32>(v.value.rgb, clamp(g * v.value.a, 0.0, 1.0));
}
