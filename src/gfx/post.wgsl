// Bloom (bright-pass + separable gaussian at half resolution) and final composite/tonemap.

struct P {
    dir: vec2<f32>,
    threshold: f32,
    knee: f32,
    intensity: f32,
    exposure: f32,
    vignette: f32,
    tonemap: f32,
    texel: vec2<f32>,
    pad: vec2<f32>,
};
@group(0) @binding(0) var ta: texture_2d<f32>;
@group(0) @binding(1) var tb: texture_2d<f32>;
@group(0) @binding(2) var s: sampler;
@group(0) @binding(3) var<uniform> p: P;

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

@fragment
fn fs_bright(v: V) -> @location(0) vec4<f32> {
    let o = p.texel;
    var c = textureSample(ta, s, v.uv + vec2<f32>(-o.x, -o.y)).rgb;
    c += textureSample(ta, s, v.uv + vec2<f32>(o.x, -o.y)).rgb;
    c += textureSample(ta, s, v.uv + vec2<f32>(-o.x, o.y)).rgb;
    c += textureSample(ta, s, v.uv + vec2<f32>(o.x, o.y)).rgb;
    c *= 0.25;
    let br = max(c.r, max(c.g, c.b));
    var soft = clamp(br - p.threshold + p.knee, 0.0, 2.0 * p.knee);
    soft = soft * soft / (4.0 * p.knee + 0.0001);
    let contrib = max(soft, br - p.threshold) / max(br, 0.0001);
    return vec4<f32>(c * contrib, 1.0);
}

@fragment
fn fs_blur(v: V) -> @location(0) vec4<f32> {
    let w = array<f32, 5>(0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);
    let step = p.dir * p.texel;
    var c = textureSample(ta, s, v.uv).rgb * w[0];
    for (var i = 1; i < 5; i++) {
        let off = step * f32(i);
        c += textureSample(ta, s, v.uv + off).rgb * w[i];
        c += textureSample(ta, s, v.uv - off).rgb * w[i];
    }
    return vec4<f32>(c, 1.0);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_composite(v: V) -> @location(0) vec4<f32> {
    var c = textureSample(ta, s, v.uv).rgb + textureSample(tb, s, v.uv).rgb * p.intensity;
    c *= p.exposure;
    if (p.tonemap > 1.5) {
        c = c / (vec3<f32>(1.0) + c);
    } else if (p.tonemap > 0.5) {
        c = aces(c);
    }
    let d = distance(v.uv, vec2<f32>(0.5));
    c *= 1.0 - p.vignette * smoothstep(0.35, 0.85, d);
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// Background picture, "cover" fit. dir = visible uv span, intensity = brightness.
@fragment
fn fs_image(v: V) -> @location(0) vec4<f32> {
    let uv = vec2<f32>(0.5) + (v.uv - vec2<f32>(0.5)) * p.dir;
    return vec4<f32>(textureSample(ta, s, uv).rgb * p.intensity, 1.0);
}
