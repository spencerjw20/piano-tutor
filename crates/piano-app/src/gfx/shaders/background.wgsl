// Full-screen backdrop: deep blue-black gradient, warm light rising from the
// keyboard, slowly drifting bokeh and faint film grain.

struct Bg {
    screen: vec2<f32>,
    time: f32,
    hit_y: f32,        // y of the keyboard's top edge (pixels)
    warmth: f32,       // 0..1 extra glow (beats, hits)
    dim: f32,          // 0..1 overall dimming for menus
    pad0: f32,
    pad1: f32,
};

@group(0) @binding(0) var<uniform> bg: Bg;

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

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2(123.34, 456.21));
    q = q + dot(q, q + 45.32);
    return fract(q.x * q.y);
}

@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
    let px = v.uv * bg.screen;
    let y = v.uv.y;
    // Base gradient: near-black at the top, deep indigo lower down.
    var col = mix(vec3(0.006, 0.007, 0.012), vec3(0.018, 0.016, 0.030), smoothstep(0.0, 1.0, y));
    // Warm light rising from the hit line.
    let hy = bg.hit_y / bg.screen.y;
    let dy = (hy - y);
    let rise = exp(-max(dy, 0.0) * 5.5) * smoothstep(-0.02, 0.0, dy);
    let cx = abs(v.uv.x - 0.5);
    col = col + vec3(0.09, 0.055, 0.018) * rise * (0.55 + bg.warmth * 0.8) * (1.0 - cx * 0.9);

    // Bokeh: a few layers of drifting soft discs.
    var bokeh = vec3(0.0);
    for (var layer = 0; layer < 3; layer = layer + 1) {
        let lf = f32(layer);
        let cell = 140.0 + lf * 90.0;
        let drift = vec2(sin(bg.time * 0.03 + lf) * 20.0, -bg.time * (6.0 + lf * 4.0));
        let q = (px + drift) / cell;
        let id = floor(q);
        let f = fract(q) - 0.5;
        let h = hash21(id + lf * 17.0);
        if (h > 0.72) {
            let off = vec2(hash21(id + 3.1), hash21(id + 7.7)) - 0.5;
            let r = 0.08 + 0.14 * hash21(id + 1.3);
            let d = length(f - off * 0.6);
            let disc = smoothstep(r, r * 0.55, d);
            let tw = 0.6 + 0.4 * sin(bg.time * (0.4 + h) + h * 30.0);
            let warm = mix(vec3(1.0, 0.72, 0.35), vec3(0.75, 0.72, 0.85), hash21(id + 9.9) * 0.7);
            bokeh = bokeh + warm * disc * tw * (0.010 + 0.007 * lf);
        }
    }
    col = col + bokeh * (1.0 - y * 0.35);

    // Film grain (very subtle).
    let n = hash21(px + fract(bg.time) * 100.0) - 0.5;
    col = col + vec3(n * 0.004);
    col = col * (1.0 - bg.dim * 0.55);
    return vec4(col, 1.0);
}
