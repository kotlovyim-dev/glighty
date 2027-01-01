// Overlay shapes and text, drawn over the finished frame. One instanced quad per element.
struct Globals {
    // xy: screen size in pixels.
    screen: vec4<f32>,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;

struct ElementIn {
    @location(0) rect: vec4<f32>,
    @location(1) atlas: vec4<f32>,
    @location(2) color: vec4<f32>,
    // x: kind, yzw: per-kind parameters.
    @location(3) params: vec4<f32>,
}

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) @interpolate(flat) params: vec4<f32>,
    @location(2) local: vec2<f32>,
    @location(3) @interpolate(flat) size: vec2<f32>,
    @location(4) @interpolate(flat) atlas: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, in: ElementIn) -> VsOut {
    let c = vec2<f32>(f32((0x16u >> vid) & 1u), f32((0x34u >> vid) & 1u));
    let px = in.rect.xy + c * in.rect.zw;
    var out: VsOut;
    out.clip_pos = vec4<f32>(
        px.x / globals.screen.x * 2.0 - 1.0,
        1.0 - px.y / globals.screen.y * 2.0,
        0.0,
        1.0,
    );
    out.color = in.color;
    out.params = in.params;
    out.local = c * in.rect.zw;
    out.size = in.rect.zw;
    out.atlas = in.atlas;
    return out;
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fill(d: f32) -> f32 {
    return clamp(0.5 - d, 0.0, 1.0);
}

fn stroke(d: f32, width: f32) -> f32 {
    return clamp(width * 0.5 + 0.5 - abs(d), 0.0, 1.0);
}

fn sd_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let kind = i32(in.params.x + 0.5);
    let a = in.params.y;
    let b = in.params.z;
    let c = in.params.w;
    let p = in.local;
    let mid = p - in.size * 0.5;
    var cover = 1.0;
    var color = in.color.rgb;

    switch kind {
        // Solid rectangle.
        case 0: {}
        // Glyph. a: gamma that keeps thin strokes even on dark and light grounds.
        case 1: {
            let texel = vec2<i32>(in.atlas.xy + floor(p));
            cover = pow(textureLoad(atlas_tex, texel, 0).r, a);
        }
        // Brushed ink strip. a: edge softness at the ends, b: seed, c: roughness of the long edges.
        case 2: {
            let bristle = noise(vec2<f32>(b * 7.3, p.y / max(c, 1.0) * 1.7 + b * 3.1));
            let fine = noise(vec2<f32>(p.x * 0.05 + b, p.y * 0.35 + b));
            let reach = a * (0.25 + 0.75 * bristle);
            let ends = smoothstep(0.0, max(reach, 1.0), min(p.x, in.size.x - p.x) - a * 0.15 * fine);
            let wave = (noise(vec2<f32>(p.x / max(c, 1.0) * 0.12 + b * 5.0, b)) * 0.7 + fine * 0.3) * c;
            let edge = clamp(min(p.y, in.size.y - p.y) - wave + 0.5, 0.0, 1.0);
            cover = ends * edge;
        }
        // Rounded box. a: radius, b: stroke width (0 fills).
        case 3: {
            let inset = select(0.0, b * 0.5 + 0.5, b > 0.0);
            let d = sd_round_box(mid, in.size * 0.5 - vec2<f32>(inset + 0.5), a);
            cover = select(fill(d), stroke(d, b), b > 0.0);
        }
        // Eye. a: how open (0 to 1), b: stroke width, c: 1 crosses it out.
        case 4: {
            let half = in.size.x * 0.5 - b;
            let lid = max(in.size.y * 0.42 * a, 0.001);
            let radius = (half * half + lid * lid) / (2.0 * lid);
            let offset = radius - lid;
            let lens = max(
                length(mid - vec2<f32>(0.0, offset)),
                length(mid + vec2<f32>(0.0, offset)),
            ) - radius;
            let pupil = length(mid) - in.size.y * 0.17;
            let closed = sd_segment(mid, vec2<f32>(-half, 0.0), vec2<f32>(half, 0.0));
            cover = max(stroke(lens, b), fill(max(pupil, lens)));
            cover = select(cover, stroke(closed, b), a < 0.08);
            let slash = sd_segment(mid, in.size * vec2<f32>(-0.32, 0.42), in.size * vec2<f32>(0.32, -0.42));
            cover = max(cover, stroke(slash, b) * c);
        }
        // Lantern. a: 1 when lit, b: stroke width.
        case 5: {
            let s = in.size.y;
            let body = sd_round_box(mid - vec2<f32>(0.0, s * 0.09), vec2<f32>(s * 0.24, s * 0.28), s * 0.06);
            let ring = length(mid + vec2<f32>(0.0, s * 0.31)) - s * 0.12;
            let base = sd_segment(mid, vec2<f32>(-s * 0.3, s * 0.42), vec2<f32>(s * 0.3, s * 0.42));
            let q = mid - vec2<f32>(0.0, s * 0.13);
            let squeeze = 1.0 + max(-q.y, 0.0) / (s * 0.11);
            let flame = length(vec2<f32>(q.x * squeeze, q.y * 0.75)) - s * 0.11;
            cover = max(stroke(body, b), max(stroke(ring, b), stroke(base, b)));
            cover = max(cover, fill(flame) * a);
            let slash = sd_segment(mid, vec2<f32>(-s * 0.4, s * 0.45), vec2<f32>(s * 0.4, -s * 0.45));
            cover = max(cover, stroke(slash, b) * (1.0 - a));
        }
        // Bell. a: 1 filled, 0 outline, b: stroke width.
        case 6: {
            let s = in.size.y;
            let t = clamp((mid.y + s * 0.34) / (s * 0.56), 0.0, 1.0);
            let half = s * (0.17 + 0.05 * t + 0.16 * pow(t, 5.0));
            let dome = max(length(mid + vec2<f32>(0.0, s * 0.17)) - s * 0.17, mid.y + s * 0.16);
            let side = max(abs(mid.x) - half, max(mid.y - s * 0.22, -mid.y - s * 0.17));
            let shape = min(side, dome);
            let clapper = length(mid - vec2<f32>(0.0, s * 0.32)) - s * 0.075;
            cover = select(stroke(shape + b * 0.5, b), fill(shape), a > 0.5);
            cover = max(cover, fill(clapper));
        }
        // Damage vignette. a: strength.
        case 7: {
            let q = p / in.size * 2.0 - 1.0;
            let ragged = noise(p * 0.012) * 0.22;
            let edge = max(abs(q.x), abs(q.y)) * 0.55 + length(q) * 0.45;
            cover = smoothstep(0.78, 1.35, edge + ragged * a) * a;
        }
        // Diamond. a: stroke width (0 fills).
        case 8: {
            let d = (abs(mid.x) + abs(mid.y) - in.size.x * 0.5) * 0.7071;
            cover = select(fill(d), stroke(d + a * 0.5, a), a > 0.0);
        }
        // Pen scribble that hides an unread notebook line. a: stroke width, b: seed.
        case 9: {
            let amp = in.size.y * 0.28;
            let w = 6.2831 / (in.size.y * 0.9);
            let y = sin(p.x * w + b) * amp * (0.5 + 0.8 * noise(vec2<f32>(p.x * 0.04, b)));
            let slope = cos(p.x * w + b) * amp * w;
            let d = (mid.y - y) / sqrt(1.0 + slope * slope);
            cover = stroke(d, a) * smoothstep(0.0, 6.0, min(p.x, in.size.x - p.x));
        }
        // Paper. a: roughness of the torn edge, b: seed.
        case 10: {
            let q = p + vec2<f32>(b * 31.0);
            let torn = (noise(q * 0.055) * 0.75 + noise(q * 0.31) * 0.25) * a;
            let inside = min(min(p.x, in.size.x - p.x), min(p.y, in.size.y - p.y));
            cover = clamp(inside - torn + 0.5, 0.0, 1.0);
            let fibre = noise(q * vec2<f32>(0.9, 0.12)) * 0.5 + noise(q * 0.7) * 0.5;
            let stain = smoothstep(0.0, 46.0, inside);
            color *= (0.93 + 0.07 * fibre) * (0.84 + 0.16 * stain);
        }
        // Left-to-right fade. a: part of the width that stays solid.
        case 11: {
            cover = 1.0 - smoothstep(a, 1.0, p.x / in.size.x);
        }
        // Ring. a: stroke width, b: part drawn, clockwise from the top.
        case 12: {
            let angle = fract(atan2(mid.x, -mid.y) / 6.2831853 + 1.0);
            cover = stroke(length(mid) - in.size.x * 0.5 + a, a) * step(angle, b);
        }
        // Mouse. a: button to press (0 none, 1 left, 2 right), b: stroke width.
        case 13: {
            let half = in.size * 0.5 - vec2<f32>(b * 0.5 + 0.5);
            let body = sd_round_box(mid, half, half.x * 0.92);
            let split = -in.size.y * 0.08;
            let across = max(abs(mid.y - split), abs(mid.x) - half.x);
            let between = max(abs(mid.x), max(mid.y - split, -mid.y - half.y));
            cover = max(stroke(body, b), max(stroke(across, b), stroke(between, b)));
            let side = select(mid.x, -mid.x, a > 1.5);
            let button = max(body + b * 0.5, max(mid.y - split, side));
            cover = max(cover, fill(button) * step(0.5, a));
            // Nothing to press: show the wheel instead, so it still reads as a mouse.
            let wheel = sd_segment(mid, vec2<f32>(0.0, -in.size.y * 0.32), vec2<f32>(0.0, -in.size.y * 0.22));
            cover = max(cover, fill(wheel - b * 1.4) * (1.0 - step(0.5, a)));
        }
        // Check mark drawn with a brush. a: brush width, b: part drawn.
        case 14: {
            let p0 = in.size * vec2<f32>(0.10, 0.56);
            let p1 = in.size * vec2<f32>(0.36, 0.84);
            let p2 = in.size * vec2<f32>(0.90, 0.14);
            let first = distance(p0, p1);
            let whole = first + distance(p1, p2);
            let drawn = b * whole;
            let down = sd_segment(p, p0, mix(p0, p1, clamp(drawn / first, 0.0, 1.0)));
            let up = sd_segment(p, p1, mix(p1, p2, clamp((drawn - first) / (whole - first), 0.0, 1.0)));
            let d = select(down, min(down, up), drawn > first);
            // The brush presses hardest at the turn and runs dry towards the tip.
            let reach = clamp(p.x / in.size.x, 0.0, 1.0);
            let press = mix(1.0, 0.42, smoothstep(0.36, 0.95, reach)) * mix(0.6, 1.0, smoothstep(0.05, 0.3, reach));
            let hairs = noise(vec2<f32>(dot(p, vec2<f32>(0.8, 0.6)) * 0.4, dot(p, vec2<f32>(-0.6, 0.8)) * 0.05));
            cover = fill(d - a * 0.5 * press + hairs * a * 0.16) * step(0.001, b);
        }
        // Speed strokes. a: strength, b: time. Thin wedges of ink that slide outwards.
        case 15: {
            let q = mid / (in.size * 0.5);
            let edge = smoothstep(0.78, 1.12, length(q));
            let turn = atan2(mid.y, mid.x) * 34.0;
            let lane = floor(turn);
            let lot = hash21(vec2<f32>(lane, 7.0));
            let across = abs(fract(turn) - 0.5) * 2.0;
            let along = fract(length(q) * 0.9 - b * (1.1 + lot) + lot * 5.0);
            let dash = smoothstep(0.0, 0.35, along) * (1.0 - smoothstep(0.55, 1.0, along));
            let thin = 1.0 - smoothstep(0.05, 0.32, across);
            cover = edge * dash * thin * step(0.55, lot) * a;
        }
        default: { cover = 0.0; }
    }

    let alpha = in.color.a * cover;
    if alpha <= 0.002 {
        discard;
    }
    return vec4<f32>(color, alpha);
}
