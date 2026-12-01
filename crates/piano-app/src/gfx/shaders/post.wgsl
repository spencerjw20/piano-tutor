// Bloom (dual-filter downsample / tent upsample) and the final composite with
// tone mapping, vignette and dithering.

struct Post {
    texel: vec2<f32>,     // 1 / source size
    threshold: f32,
    intensity: f32,
    vignette: f32,
    exposure: f32,
    time: f32,
    pad: f32,
};

@group(0) @binding(0) var<uniform> pp: Post;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var bloom_tex: texture_2d<f32>;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VOut {
    let p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    var o: VOut;
    o.pos = vec4(p[vi], 0.0, 1.0);
    o.uv = vec2(p[vi].x * 0.5 + 0.5, 0.5 - p[vi].y * 0.5);
    return o;
}

fn tap(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(src, samp, uv, 0.0).rgb;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

// First downsample: soft threshold + Karis average against fireflies.
@fragment
fn fs_prefilter(v: VOut) -> @location(0) vec4<f32> {
    let o = pp.texel;
    let a = tap(v.uv + vec2(-o.x, -o.y));
    let b = tap(v.uv + vec2(o.x, -o.y));
    let c = tap(v.uv + vec2(-o.x, o.y));
    let d = tap(v.uv + vec2(o.x, o.y));
    let wa = 1.0 / (1.0 + luma(a));
    let wb = 1.0 / (1.0 + luma(b));
    let wc = 1.0 / (1.0 + luma(c));
    let wd = 1.0 / (1.0 + luma(d));
    var col = (a * wa + b * wb + c * wc + d * wd) / (wa + wb + wc + wd);
    let l = luma(col);
    let knee = pp.threshold * 0.6;
    let soft = clamp(l - pp.threshold + knee, 0.0, 2.0 * knee);
    let contrib = max(soft * soft / (4.0 * knee + 1e-4), l - pp.threshold) / max(l, 1e-4);
    return vec4(col * max(contrib, 0.0), 1.0);
}

@fragment
fn fs_down(v: VOut) -> @location(0) vec4<f32> {
    let o = pp.texel;
    var c = tap(v.uv) * 4.0;
    c = c + tap(v.uv + vec2(-o.x, -o.y));
    c = c + tap(v.uv + vec2(o.x, -o.y));
    c = c + tap(v.uv + vec2(-o.x, o.y));
    c = c + tap(v.uv + vec2(o.x, o.y));
    return vec4(c / 8.0, 1.0);
}

@fragment
fn fs_up(v: VOut) -> @location(0) vec4<f32> {
    let o = pp.texel;
    var c = tap(v.uv + vec2(-o.x * 2.0, 0.0));
    c = c + tap(v.uv + vec2(o.x * 2.0, 0.0));
    c = c + tap(v.uv + vec2(0.0, -o.y * 2.0));
    c = c + tap(v.uv + vec2(0.0, o.y * 2.0));
    c = c + tap(v.uv + vec2(-o.x, -o.y)) * 2.0;
    c = c + tap(v.uv + vec2(o.x, -o.y)) * 2.0;
    c = c + tap(v.uv + vec2(-o.x, o.y)) * 2.0;
    c = c + tap(v.uv + vec2(o.x, o.y)) * 2.0;
    return vec4(c / 12.0, 1.0);
}

fn aces(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51; let b = 0.03; let c = 2.43; let d = 0.59; let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3(0.0), vec3(1.0));
}

// Linear below a knee, smooth exponential shoulder above: whites stay white,
// highlights roll off gently instead of clipping.
fn shoulder(x: f32) -> f32 {
    let k = 0.72;
    if (x <= k) { return x; }
    return k + (1.0 - k) * (1.0 - exp(-(x - k) / (1.0 - k)));
}

fn tonemap(c: vec3<f32>) -> vec3<f32> {
    // Compress on the max channel to keep hue (avoids yellow -> white shifts).
    let m = max(max(c.r, c.g), c.b);
    if (m <= 0.72) { return c; }
    let s = shoulder(m) / m;
    let mapped = c * s;
    // Very bright light desaturates a little, like film.
    let l = dot(mapped, vec3(0.2126, 0.7152, 0.0722));
    let over = clamp((m - 4.0) / 12.0, 0.0, 0.3);
    return mix(mapped, vec3(l), over);
}

fn hash12(p: vec2<f32>) -> f32 {
    let p3 = fract(vec3(p.xyx) * 0.1031);
    let q = p3 + dot(p3, p3.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

@fragment
fn fs_composite(v: VOut) -> @location(0) vec4<f32> {
    let hdr = tap(v.uv);
    let bloom = textureSampleLevel(bloom_tex, samp, v.uv, 0.0).rgb;
    var c = (hdr + bloom * pp.intensity) * pp.exposure;
    c = tonemap(c);
    // vignette
    let d = v.uv - 0.5;
    let vig = 1.0 - dot(d, d) * pp.vignette;
    c = c * clamp(vig, 0.0, 1.0);
    // dither to hide banding in the dark gradient (output is sRGB-encoded by the surface)
    let n = (hash12(v.uv * 4096.0 + pp.time) - 0.5) / 255.0;
    c = c + vec3(n);
    return vec4(c, 1.0);
}
