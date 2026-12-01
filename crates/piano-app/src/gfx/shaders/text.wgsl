// Glyph quads sampled from a coverage atlas.

struct Globals {
    screen: vec2<f32>,
    time: f32,
    scale: f32,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Inst {
    @location(0) rect: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Inst) -> VOut {
    let corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    let c = corners[vi];
    let p = inst.rect.xy + c * inst.rect.zw;
    var o: VOut;
    o.pos = vec4(p.x / g.screen.x * 2.0 - 1.0, 1.0 - p.y / g.screen.y * 2.0, 0.0, 1.0);
    o.uv = inst.uv.xy + c * inst.uv.zw;
    o.color = inst.color;
    return o;
}

@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
    let cov = textureSampleLevel(atlas, samp, v.uv, 0.0).r;
    // Slight gamma on coverage keeps light-on-dark text crisp.
    let a = pow(cov, 0.85) * v.color.a;
    return vec4(v.color.rgb * a, a);
}
