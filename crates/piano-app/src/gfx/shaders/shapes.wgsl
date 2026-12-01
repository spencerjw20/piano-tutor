// Instanced signed-distance-field shapes: rounded rectangles with gradients,
// borders and glows, soft blobs (particles, light), vector icons, progress
// rings and frosted-glass panels. Everything in the app's UI and scene is
// drawn with this one shader.

struct Globals {
    screen: vec2<f32>,
    time: f32,
    scale: f32,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var blur_tex: texture_2d<f32>;
@group(0) @binding(2) var blur_samp: sampler;

struct Inst {
    @location(0) rect: vec4<f32>,      // x, y, w, h (pixels)
    @location(1) radii: vec4<f32>,     // tl, tr, br, bl
    @location(2) c0: vec4<f32>,        // top colour (linear, straight alpha)
    @location(3) c1: vec4<f32>,        // bottom colour
    @location(4) border: vec4<f32>,    // border colour
    @location(5) p: vec4<f32>,         // border width, softness, kind, extra
    @location(6) p2: vec4<f32>,        // rotation (rad), extra2, extra3, extra4
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(9) pad: f32,
    @location(0) local: vec2<f32>,     // pixel position relative to rect centre (unrotated)
    @location(1) half: vec2<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) c0: vec4<f32>,
    @location(4) c1: vec4<f32>,
    @location(5) border: vec4<f32>,
    @location(6) p: vec4<f32>,
    @location(7) p2: vec4<f32>,
    @location(8) screen_uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Inst) -> VOut {
    let corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    let c = corners[vi];
    let half = inst.rect.zw * 0.5;
    // Room around the shape for anti-aliasing and glow.
    let kind = i32(inst.p.z + 0.5);
    // Glows need room: exp(-d/soft) is negligible after ~6 softness radii.
    let pad = 2.0 + inst.p.y * 6.0;
    let local = (c * 2.0 - 1.0) * (half + vec2(pad));
    let ang = inst.p2.x;
    let rot = mat2x2<f32>(cos(ang), sin(ang), -sin(ang), cos(ang));
    let centre = inst.rect.xy + half;
    let world = centre + rot * local;
    var o: VOut;
    o.pos = vec4(world.x / g.screen.x * 2.0 - 1.0, 1.0 - world.y / g.screen.y * 2.0, 0.0, 1.0);
    o.local = local;
    o.half = half;
    o.radii = inst.radii;
    o.c0 = inst.c0;
    o.c1 = inst.c1;
    o.border = inst.border;
    o.p = inst.p;
    o.p2 = inst.p2;
    o.screen_uv = world / g.screen;
    o.pad = pad;
    return o;
}

fn sd_round_box(p: vec2<f32>, b: vec2<f32>, r4: vec4<f32>) -> f32 {
    // r4: tl, tr, br, bl ; y grows downward
    var r = select(r4.zw, r4.yx, p.y < 0.0);   // top: (tr, tl)  bottom: (br, bl)
    r.x = select(r.y, r.x, p.x > 0.0);
    let q = abs(p) - b + vec2(r.x);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r.x;
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

fn sd_triangle(p: vec2<f32>, p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> f32 {
    let e0 = p1 - p0; let e1 = p2 - p1; let e2 = p0 - p2;
    let v0 = p - p0; let v1 = p - p1; let v2 = p - p2;
    let pq0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    let pq1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    let pq2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    let s = sign(e0.x * e2.y - e0.y * e2.x);
    let d = min(min(vec2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
                    vec2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))),
                    vec2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

fn sd_arc(p: vec2<f32>, r: f32, a0: f32, a1: f32) -> f32 {
    // Distance to an arc of radius r from angle a0 to a1 (radians, a0 < a1).
    let ang = atan2(p.y, p.x);
    var a = ang;
    if (a < a0) { a = a + 6.2831853; }
    if (a >= a0 && a <= a1) {
        return abs(length(p) - r);
    }
    let pa = vec2(cos(a0), sin(a0)) * r;
    let pb = vec2(cos(a1), sin(a1)) * r;
    return min(length(p - pa), length(p - pb));
}

fn sd_star(p_in: vec2<f32>, r: f32, rf: f32) -> f32 {
    // 5-pointed star (Inigo Quilez)
    let k1 = vec2(0.809016994375, -0.587785252292);
    let k2 = vec2(-k1.x, k1.y);
    var p = vec2(abs(p_in.x), -p_in.y);
    p = p - 2.0 * max(dot(k1, p), 0.0) * k1;
    p = p - 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y = p.y - r;
    let ba = rf * vec2(-k1.y, k1.x) - vec2(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

// Icons are drawn in a unit box [-1, 1]^2 and scaled to the shape.
fn icon_sd(id: i32, p: vec2<f32>) -> f32 {
    let w = 0.11; // stroke half-width in unit space
    switch id {
        case 0: { // play
            return sd_triangle(p, vec2(-0.55, -0.75), vec2(0.8, 0.0), vec2(-0.55, 0.75)) - 0.04;
        }
        case 1: { // pause
            let a = sd_round_box(p - vec2(-0.38, 0.0), vec2(0.17, 0.72), vec4(0.06));
            let b = sd_round_box(p - vec2(0.38, 0.0), vec2(0.17, 0.72), vec4(0.06));
            return min(a, b);
        }
        case 2: { // restart (open circle with arrow head)
            let ring = sd_arc(p, 0.68, -1.2, 4.2) - w;
            let head = sd_triangle(p, vec2(0.08, -1.0), vec2(0.62, -0.62), vec2(0.08, -0.25));
            return min(ring, head);
        }
        case 3: { // back chevron
            return min(sd_segment(p, vec2(0.35, -0.7), vec2(-0.3, 0.0)), sd_segment(p, vec2(-0.3, 0.0), vec2(0.35, 0.7))) - w * 1.2;
        }
        case 4: { // settings gear
            let r = length(p);
            let a = atan2(p.y, p.x);
            let teeth = smoothstep(-0.25, 0.25, cos(a * 8.0)) * 0.16;
            let outer = r - (0.68 + teeth);
            let inner = 0.27 - r;
            return max(outer, inner);
        }
        case 5: { // star (filled)
            return sd_star(p, 0.95, 0.45);
        }
        case 6: { // check
            return min(sd_segment(p, vec2(-0.65, 0.05), vec2(-0.2, 0.5)), sd_segment(p, vec2(-0.2, 0.5), vec2(0.7, -0.5))) - w * 1.2;
        }
        case 7: { // close
            return min(sd_segment(p, vec2(-0.6, -0.6), vec2(0.6, 0.6)), sd_segment(p, vec2(-0.6, 0.6), vec2(0.6, -0.6))) - w * 1.2;
        }
        case 8: { // microphone
            let cap = sd_round_box(p - vec2(0.0, -0.3), vec2(0.28, 0.5), vec4(0.28));
            let cup = sd_arc(p - vec2(0.0, -0.18), 0.52, 0.0, 3.1416) - w * 0.8;
            let stem = sd_segment(p, vec2(0.0, 0.34), vec2(0.0, 0.8)) - w * 0.8;
            let base = sd_segment(p, vec2(-0.32, 0.82), vec2(0.32, 0.82)) - w * 0.8;
            return min(min(cap, cup), min(stem, base));
        }
        case 9: { // music note
            let head = length((p - vec2(-0.28, 0.5)) * vec2(1.0, 1.35)) - 0.3;
            let stem = sd_round_box(p - vec2(0.0, -0.1), vec2(0.07, 0.62), vec4(0.03));
            let flag = sd_segment(p, vec2(0.02, -0.72), vec2(0.5, -0.35)) - w;
            return min(min(head, stem), flag);
        }
        case 10: { // metronome / tempo
            let body = sd_triangle(p, vec2(-0.55, 0.85), vec2(0.55, 0.85), vec2(0.0, -0.85));
            let hollow = max(body, -(sd_triangle(p, vec2(-0.35, 0.7), vec2(0.35, 0.7), vec2(0.0, -0.55))));
            let arm = sd_segment(p, vec2(0.0, 0.55), vec2(0.45, -0.55)) - w * 0.8;
            return min(hollow, arm);
        }
        case 11: { // loop (two arrows)
            let top = sd_arc(p, 0.62, 3.6, 5.9) - w;
            let bot = sd_arc(p, 0.62, 0.45, 2.75) - w;
            let h1 = sd_triangle(p, vec2(0.38, -0.85), vec2(0.82, -0.45), vec2(0.3, -0.3));
            let h2 = sd_triangle(p, vec2(-0.38, 0.85), vec2(-0.82, 0.45), vec2(-0.3, 0.3));
            return min(min(top, bot), min(h1, h2));
        }
        case 12: { // ear / echo: sound waves
            let dot_ = length(p - vec2(-0.55, 0.0)) - 0.18;
            let w1 = sd_arc(p - vec2(-0.55, 0.0), 0.5, -0.8, 0.8) - w * 0.9;
            let w2 = sd_arc(p - vec2(-0.55, 0.0), 0.95, -0.8, 0.8) - w * 0.9;
            return min(dot_, min(w1, w2));
        }
        case 13: { // headphones / listen
            let band = sd_arc(p, 0.72, 3.1416, 6.2831) - w;
            let l = sd_round_box(p - vec2(-0.62, 0.35), vec2(0.17, 0.32), vec4(0.1));
            let r = sd_round_box(p - vec2(0.62, 0.35), vec2(0.17, 0.32), vec4(0.1));
            return min(band, min(l, r));
        }
        case 14: { // target / performance
            let r1 = abs(length(p) - 0.78) - w * 0.8;
            let r2 = abs(length(p) - 0.42) - w * 0.8;
            let c = length(p) - 0.12;
            return min(r1, min(r2, c));
        }
        case 15: { // graduation / learn: open book
            let l = sd_triangle(p, vec2(-0.9, -0.55), vec2(-0.05, -0.35), vec2(-0.05, 0.7));
            let l2 = min(l, sd_triangle(p, vec2(-0.9, -0.55), vec2(-0.05, 0.7), vec2(-0.9, 0.5)));
            let r = sd_triangle(p, vec2(0.9, -0.55), vec2(0.05, -0.35), vec2(0.05, 0.7));
            let r2 = min(r, sd_triangle(p, vec2(0.9, -0.55), vec2(0.05, 0.7), vec2(0.9, 0.5)));
            return min(l2, r2);
        }
        case 16: { // shield / perfect run: flame-ish diamond
            return sd_triangle(p, vec2(0.0, -0.95), vec2(0.8, 0.0), vec2(0.0, 0.95)) * 0.5 + sd_triangle(p, vec2(0.0, -0.95), vec2(-0.8, 0.0), vec2(0.0, 0.95)) * 0.5;
        }
        case 17: { // keyboard / free play
            let outer = abs(sd_round_box(p, vec2(0.9, 0.55), vec4(0.12))) - w * 0.7;
            let k1 = sd_round_box(p - vec2(-0.38, -0.12), vec2(0.09, 0.3), vec4(0.02));
            let k2 = sd_round_box(p - vec2(0.0, -0.12), vec2(0.09, 0.3), vec4(0.02));
            let k3 = sd_round_box(p - vec2(0.38, -0.12), vec2(0.09, 0.3), vec4(0.02));
            return min(outer, min(k1, min(k2, k3)));
        }
        case 18: { // plus / import
            return min(sd_segment(p, vec2(0.0, -0.7), vec2(0.0, 0.7)), sd_segment(p, vec2(-0.7, 0.0), vec2(0.7, 0.0))) - w * 1.1;
        }
        case 19: { // chevron right
            return min(sd_segment(p, vec2(-0.3, -0.7), vec2(0.35, 0.0)), sd_segment(p, vec2(0.35, 0.0), vec2(-0.3, 0.7))) - w * 1.2;
        }
        case 20: { // search magnifier
            let ring = abs(length(p - vec2(-0.15, -0.15)) - 0.5) - w;
            let handle = sd_segment(p, vec2(0.22, 0.22), vec2(0.72, 0.72)) - w * 1.3;
            return min(ring, handle);
        }
        case 21: { // speaker / volume
            let body = sd_round_box(p - vec2(-0.55, 0.0), vec2(0.18, 0.25), vec4(0.04));
            let cone = sd_triangle(p, vec2(-0.5, -0.25), vec2(0.0, -0.7), vec2(0.0, 0.7));
            let cone2 = min(cone, sd_triangle(p, vec2(-0.5, -0.25), vec2(0.0, 0.7), vec2(-0.5, 0.25)));
            let w1 = sd_arc(p - vec2(0.05, 0.0), 0.4, -0.8, 0.8) - w * 0.8;
            let w2 = sd_arc(p - vec2(0.05, 0.0), 0.72, -0.8, 0.8) - w * 0.8;
            return min(min(body, cone2), min(w1, w2));
        }
        case 22: { // fullscreen
            let a = min(sd_segment(p, vec2(-0.8, -0.35), vec2(-0.8, -0.8)), sd_segment(p, vec2(-0.8, -0.8), vec2(-0.35, -0.8)));
            let b = min(sd_segment(p, vec2(0.8, 0.35), vec2(0.8, 0.8)), sd_segment(p, vec2(0.8, 0.8), vec2(0.35, 0.8)));
            let c = min(sd_segment(p, vec2(0.35, -0.8), vec2(0.8, -0.8)), sd_segment(p, vec2(0.8, -0.8), vec2(0.8, -0.35)));
            let d = min(sd_segment(p, vec2(-0.35, 0.8), vec2(-0.8, 0.8)), sd_segment(p, vec2(-0.8, 0.8), vec2(-0.8, 0.35)));
            return min(min(a, b), min(c, d)) - w;
        }
        default: {
            return length(p) - 0.5;
        }
    }
}

// Exponential halo that reaches exactly zero at the edge of the quad.
fn halo(d: f32, soft: f32, pad: f32) -> f32 {
    let e = exp(-max(d, 0.0) / max(soft, 0.001));
    let edge = 1.0 - smoothstep(pad * 0.55, pad * 0.98, d);
    return e * edge;
}

@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
    let kind = i32(v.p.z + 0.5);
    let soft = v.p.y;
    let bw = v.p.x;
    // vertical gradient position 0..1
    let t = clamp(v.local.y / (2.0 * v.half.y) + 0.5, 0.0, 1.0);
    var col = mix(v.c0, v.c1, t);
    var out = vec4(0.0);

    if (kind == 1) {
        // Soft glowing blob: a rounded rect core with an exponential halo.
        let d = sd_round_box(v.local, v.half, v.radii);
        let core = 1.0 - smoothstep(-0.75, 0.75, d);
        let h = halo(d, soft, v.pad) * v.p.w;
        let a = clamp(core + h, 0.0, 1.0);
        out = vec4(col.rgb * col.a * a, col.a * a);
        return out;
    }

    if (kind == 2) {
        // Icon: unit-space SDF scaled to the rect.
        let s = min(v.half.x, v.half.y);
        let p = v.local / s;
        let d = icon_sd(i32(v.p.w + 0.5), p) * s;
        let a = 1.0 - smoothstep(-0.6, 0.6, d);
        // optional glow
        let h = select(0.0, halo(d, soft, v.pad) * 0.6, soft > 0.0);
        let aa = clamp(a + h, 0.0, 1.0);
        return vec4(col.rgb * col.a * aa, col.a * aa);
    }

    if (kind == 3) {
        // Progress ring: p.w = fraction 0..1, bw = thickness
        let r = min(v.half.x, v.half.y) - bw * 0.5;
        let frac = clamp(v.p.w, 0.0, 1.0);
        let track = abs(length(v.local) - r) - bw * 0.5;
        var ang = atan2(v.local.x, -v.local.y); // 0 at top, clockwise
        if (ang < 0.0) { ang = ang + 6.2831853; }
        let on = ang <= frac * 6.2831853;
        let a = 1.0 - smoothstep(-0.7, 0.7, track);
        let c = select(v.border, col, on);
        return vec4(c.rgb * c.a * a, c.a * a);
    }

    let d = sd_round_box(v.local, v.half, v.radii);
    let fill_a = 1.0 - smoothstep(-0.6, 0.6, d);

    if (kind == 4) {
        // Frosted glass: blurred scene behind, tinted.
        let bg = textureSampleLevel(blur_tex, blur_samp, v.screen_uv, 0.0).rgb;
        let tint = col;
        let glass = mix(bg * 0.55, tint.rgb, tint.a);
        // faint top sheen
        let sheen = (1.0 - t) * 0.035;
        var c = vec4(glass + vec3(sheen), 1.0);
        let inner = d + bw;
        let edge = (1.0 - smoothstep(-0.6, 0.6, d)) * smoothstep(-0.6, 0.6, inner);
        c = vec4(mix(c.rgb, v.border.rgb, edge * v.border.a), 1.0);
        out = c * fill_a * v.p2.y;
        // drop shadow outside
        let sh = 0.0 * d;
        out = out + vec4(0.0, 0.0, 0.0, sh * v.p2.y);
        return out;
    }

    // kind 0: filled rounded rect with optional border and outer glow (soft)
    var c = vec4(col.rgb * col.a, col.a) * fill_a;
    if (bw > 0.0) {
        let inner = d + bw;
        let edge = fill_a * smoothstep(-0.6, 0.6, inner);
        let bc = vec4(v.border.rgb * v.border.a, v.border.a);
        c = mix(c, bc, edge * select(1.0, 0.0, v.border.a <= 0.0));
        if (col.a <= 0.0) {
            c = bc * edge;
        }
    }
    if (soft > 0.0) {
        // outer glow in the border colour (or fill colour)
        let gc = select(col, v.border, v.border.a > 0.0);
        let glow = halo(d, soft, v.pad) * (1.0 - fill_a) * v.p.w;
        c = c + vec4(gc.rgb * glow, glow * gc.a);
    }
    return c;
}
