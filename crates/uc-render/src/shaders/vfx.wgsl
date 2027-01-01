// Rift tears, flames, embers, falling ash and ground mist. Every sprite is placed from its
// seed and the visual clock, so there is no particle state to keep on the CPU.
// Output is premultiplied: alpha is how much the sprite hides what is behind it.

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;
@group(1) @binding(0)
var depth_tex: texture_depth_2d;

const V_TEAR: i32 = 0;
const V_FLAME: i32 = 1;
const V_EMBER: i32 = 2;
const V_ASH: i32 = 3;
const V_MIST: i32 = 4;
const V_SMOKE: i32 = 5;
const V_GLASS: i32 = 6;
const V_SHAFT: i32 = 7;
const V_BIRD: i32 = 8;
const V_PAPER: i32 = 9;
const V_STONE: i32 = 10;
const V_DUST: i32 = 11;
const V_MOTE: i32 = 12;
const V_STEAM: i32 = 13;
const V_DRIP: i32 = 14;
const V_TAP: i32 = 15;
const V_MOTH: i32 = 16;
const V_GLOW: i32 = 17;
const V_GLINT: i32 = 18;
const V_FLARE: i32 = 19;

struct SpriteIn {
    // xyz: anchor, w: kind
    @location(0) pos_kind: vec4<f32>,
    // x: half width, y: half height, z: seed 0..1, w: strength
    @location(1) shape: vec4<f32>,
}

struct SpriteOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) kind_seed: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
}

fn wrap(p: vec3<f32>, center: vec3<f32>, size: vec3<f32>) -> vec3<f32> {
    let rel = (p - center) / size + 0.5;
    return center + (fract(rel) - 0.5) * size;
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32, s: SpriteIn) -> SpriteOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let c = corners[idx];
    let kind = i32(s.pos_kind.w + 0.5);
    let seed = s.shape.z;
    let t = frame.eye_time.w;
    let eye = frame.eye_time.xyz;
    let r = hash22(vec2<f32>(seed * 913.0, seed * 377.0 + 3.0));
    let r2 = hash22(vec2<f32>(seed * 531.0 + 9.0, seed * 219.0));
    var center = s.pos_kind.xyz;
    var half = s.shape.xy;
    var strength = s.shape.w;
    var upright = true;

    if (kind == V_EMBER) {
        // Rise, drift, slow down and die out.
        let life = 2.2 + r.x * 2.6;
        let a = fract(t / life + r.y);
        let ang = r2.x * 6.2831853;
        let spread = s.shape.x * (0.25 + 0.75 * sqrt(r2.y));
        center = center + vec3<f32>(cos(ang) * spread, 0.0, sin(ang) * spread);
        center = center + vec3<f32>(
            sin(t * 0.9 + seed * 60.0) * 0.30 * a + a * 0.35,
            s.shape.y * (a * 1.5 - 0.5 * a * a),
            cos(t * 0.7 + seed * 40.0) * 0.30 * a,
        );
        let d = length(center - eye);
        let size = max(0.007 + 0.009 * r.x, d * 0.0010);
        half = vec2<f32>(size, size * (1.0 + 1.6 * r2.x));
        strength = strength * smoothstep(0.0, 0.08, a) * (1.0 - a * a) * smoothstep(0.8, 2.6, d);
        upright = false;
    } else if (kind == V_ASH) {
        let fall = vec3<f32>(
            t * 0.16 + sin(t * 0.7 + seed * 80.0) * 0.22,
            -t * (0.16 + 0.18 * r.x),
            t * 0.07 + cos(t * 0.55 + seed * 50.0) * 0.22,
        );
        let size = vec3<f32>(15.0, 6.5, 15.0);
        let start = vec3<f32>(r.x, r2.x, r.y) * size * 7.0;
        center = wrap(start + fall, eye, size);
        let d = length(center - eye);
        let q = max(0.004 + 0.007 * r2.y, d * 0.0009);
        half = vec2<f32>(q, q * (0.5 + 0.5 * abs(sin(t * 1.3 + seed * 30.0))));
        strength = strength * smoothstep(1.2, 2.8, d) * (1.0 - smoothstep(5.0, 7.4, d));
        upright = false;
    } else if (kind == V_MIST) {
        let size = vec3<f32>(34.0, 1.0, 34.0);
        let start = vec3<f32>(r.x * 340.0, 0.0, r.y * 340.0);
        let m = wrap(start + vec3<f32>(t * 0.20, 0.0, t * 0.09), eye, size);
        center = vec3<f32>(m.x, 0.28 + 0.42 * r2.x, m.z);
        let d = length(center - eye);
        strength = strength * smoothstep(3.0, 7.5, d) * (1.0 - smoothstep(13.0, 17.0, d));
    } else if (kind == V_SMOKE) {
        let life = 4.5 + r.x * 2.0;
        let a = fract(t / life + r.y);
        center = center + vec3<f32>((r2.x - 0.5) * 1.4 + a * 1.1, 1.8 + a * 4.6, (r2.y - 0.5) * 1.4);
        half = half * (0.7 + 1.5 * a);
        strength = strength * smoothstep(0.0, 0.2, a) * (1.0 - a);
    } else if (kind == V_MOTE) {
        center = center + vec3<f32>(sin(t * 0.21 + seed * 70.0), 0.5 * sin(t * 0.17 + seed * 31.0), cos(t * 0.19 + seed * 53.0)) * 0.35;
        let d = length(center - eye);
        half = vec2<f32>(max(half.x, d * 0.0009));
        strength = strength * smoothstep(0.6, 1.6, d);
        upright = false;
    } else if (kind == V_STEAM) {
        // Thin wisps: rise, widen, vanish.
        let life = 2.6 + r.x * 1.6;
        let a = fract(t / life + r.y);
        center = center + vec3<f32>((r2.x - 0.5) * 0.06 + sin(t * 0.8 + seed * 30.0) * 0.05 * a, 0.03 + half.y * 0.75 * a + half.y * 0.25, (r2.y - 0.5) * 0.06);
        half = half * vec2<f32>(0.7 + 1.8 * a, 0.35 + 0.45 * a);
        strength = strength * smoothstep(0.0, 0.18, a) * (1.0 - a);
    } else if (kind == V_DRIP) {
        // Gathers on the pipe, lets go, falls faster and faster.
        let life = 2.3 + r.x * 2.2;
        let a = fract(t / life + r.y) * life;
        let f = max(a - (life - 0.75), 0.0);
        center.y = center.y - 4.9 * f * f;
        half = vec2<f32>(half.x * min(a * 0.9, 1.0), half.y * min(a * 0.9, 1.0) * (1.0 + 2.0 * f));
        strength = strength * step(f, 0.72);
    } else if (kind == V_MOTH) {
        let w = t * (1.3 + r.x) + seed * 80.0;
        center = center + vec3<f32>(sin(w) * 0.20 + sin(w * 2.7) * 0.09, sin(w * 1.9 + 2.0) * 0.11 - 0.05, cos(w * 1.2) * 0.20 + sin(w * 3.1) * 0.07);
        half = half * vec2<f32>(0.35 + 0.65 * abs(sin(t * 13.0 + seed * 9.0)), 1.0);
        upright = false;
    } else if (kind == V_FLARE) {
        // A column stands upright, a round glow faces the camera.
        upright = half.y > half.x * 1.5;
    } else if (kind == V_GLOW || kind == V_GLINT) {
        upright = false;
    } else if (kind == V_BIRD || kind == V_STONE || kind == V_PAPER) {
        half = abs(half);
        upright = kind == V_BIRD && s.shape.y > 0.0;
    }
    // Ash and mist stay out of a room.
    if ((kind == V_ASH || kind == V_MIST) && in_room(vec3<f32>(center.x, 1.2, center.z))) {
        strength = 0.0;
    }

    // Turn the sprite to the camera. Tears and flames stay upright.
    let to_eye = eye - center;
    var fwd = normalize(select(to_eye, vec3<f32>(to_eye.x, 0.0, to_eye.z), upright) + vec3<f32>(0.0001, 0.0, 0.0));
    var right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), fwd));
    var up = select(cross(fwd, right), vec3<f32>(0.0, 1.0, 0.0), upright);
    if (kind == V_GLASS || kind == V_SHAFT) {
        // These hang in the wall and do not turn to the camera.
        right = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), seed > 0.5);
        if (kind == V_SHAFT) {
            up = -normalize(frame.moon_dir.xyz);
            center = center - up * half.y;
        }
    }
    if (kind == V_PAPER || kind == V_STONE) {
        // Turning over and over, slowly.
        let a = t * (0.35 + 0.8 * seed) * select(1.0, 0.25, kind == V_STONE) + seed * 40.0;
        let r0 = right;
        right = r0 * cos(a) + up * sin(a);
        up = up * cos(a) - r0 * sin(a);
        if (kind == V_PAPER) {
            half.y = half.y * (0.25 + 0.75 * abs(sin(t * (0.8 + seed) + seed * 17.0)));
        }
    }
    let world = center + right * (c.x * half.x) + up * (c.y * half.y);

    var out: SpriteOut;
    out.clip_pos = frame.view_proj * vec4<f32>(world, 1.0);
    if (strength <= 0.002) {
        out.clip_pos = vec4<f32>(0.0, 0.0, -2.0, 1.0);
    }
    out.uv = c;
    out.kind_seed = vec4<f32>(f32(kind), seed, strength, half.x / max(half.y, 0.001));
    if (kind == V_GLASS) {
        out.kind_seed.w = half.x;
        out.uv = c * half;
    } else if (kind == V_BIRD) {
        out.kind_seed.w = select(0.0, 1.0, s.shape.y < 0.0);
    }
    out.world_pos = world;
    return out;
}

// Straight segments between random points: a torn edge rather than a wave.
fn jag(y: f32, seed: f32) -> f32 {
    let i = floor(y);
    return mix(hash21(vec2<f32>(i, seed)), hash21(vec2<f32>(i + 1.0, seed)), fract(y)) - 0.5;
}

fn linear_z(d: f32) -> f32 {
    let n = frame.flags.z;
    let f = frame.flags.w;
    return n * f / max(f - d * (f - n), 0.0001);
}

fn ember_ramp(h: f32) -> vec3<f32> {
    let a = mix(vec3<f32>(0.30, 0.030, 0.004), vec3<f32>(1.0, 0.20, 0.018), smoothstep(0.0, 0.45, h));
    let b = mix(a, vec3<f32>(1.35, 0.46, 0.065), smoothstep(0.40, 0.80, h));
    return mix(b, vec3<f32>(1.75, 0.98, 0.34), smoothstep(0.80, 1.0, h));
}

@fragment
fn fs_main(in: SpriteOut) -> @location(0) vec4<f32> {
    let kind = i32(in.kind_seed.x + 0.5);
    let seed = in.kind_seed.y;
    let strength = in.kind_seed.z;
    let t = frame.eye_time.w;
    let uv = in.uv;

    // Compare with the scene by hand so sprites melt into walls instead of being sliced.
    let scene_z = linear_z(textureLoad(depth_tex, vec2<i32>(in.clip_pos.xy), 0));
    let own_z = linear_z(in.clip_pos.z);
    var soft = 0.10;
    if (kind == V_MIST || kind == V_SMOKE) {
        soft = 0.9;
    } else if (kind == V_TEAR) {
        soft = 0.35;
    } else if (kind == V_DUST || kind == V_SHAFT) {
        soft = 0.8;
    } else if (kind == V_GLASS || kind == V_PAPER || kind == V_BIRD) {
        soft = 0.01;
    }
    if (kind == V_FLARE) {
        soft = 0.30;
    } else if (kind == V_GLOW) {
        soft = 0.45;
    } else if (kind == V_DRIP || kind == V_TAP || kind == V_MOTH || kind == V_GLINT) {
        soft = 0.02;
    }
    let vis = clamp((scene_z - own_z) / soft, 0.0, 1.0);
    if (vis <= 0.0) {
        discard;
    }

    var rgb = vec3<f32>(0.0);
    var a = 0.0;

    if (kind == V_TEAR) {
        let y = uv.y;
        let aspect = in.kind_seed.w;
        let sd = floor(seed * 97.0);
        // The edge creeps: two torn outlines blend into each other over a few seconds.
        let ph = t * 0.22;
        let s0 = sd + floor(ph);
        let bl = smoothstep(0.0, 1.0, fract(ph));
        let cx = (mix(jag(y * 2.2 + 9.0, sd), jag(y * 2.2 + 9.0, sd + 1.0), 0.0)) * 0.50
            + mix(jag(y * 7.0 + 50.0, s0), jag(y * 7.0 + 50.0, s0 + 1.0), bl) * 0.16;
        let body = pow(max(1.0 - pow(abs(y) * 1.04, 1.5), 0.0), 1.1);
        let ragged = mix(jag(y * 13.0 + 80.0, s0 + 7.0), jag(y * 13.0 + 80.0, s0 + 8.0), bl);
        // `strength` is how far it is open: a hairline first, a wound at 1.
        let open = strength;
        let w = open * body * (0.23 + 0.15 * jag(y * 3.3 + 21.0, sd + 5.0) + 0.10 * ragged)
            // Never thinner than a pixel and a half: the first crack is seen from across the square.
            + max(0.016 * body, fwidth(uv.x) * 0.8 * step(0.02, body));
        let x = uv.x - cx * (0.4 + 0.6 * body);
        let d = (abs(x) - w) * aspect;

        // Cracks that fork off the main wound.
        var crack = 9.0;
        for (var i = 0; i < 5; i = i + 1) {
            let fi = f32(i);
            let y0 = -0.62 + 0.30 * fi + 0.1 * jag(fi + 0.5, sd + 2.0);
            let ripe = smoothstep(0.25, 0.9, open);
            let side = select(-1.0, 1.0, (i % 2) == 0);
            let run = x * side;
            let slope = 0.35 + 0.5 * hash21(vec2<f32>(fi, sd));
            let cy = y0 + run * slope + jag(run * 9.0 + 30.0, sd + fi) * 0.16;
            let reach = ripe * (0.42 + 0.34 * hash21(vec2<f32>(fi, sd + 4.0))) + 0.001;
            let thin = 0.014 * (1.0 - run / reach);
            if (run > 0.0 && run < reach) {
                crack = min(crack, abs(y - cy) - thin);
            }
        }

        let breathe = 1.0 + 0.10 * sin(t * 1.9);
        let rim = exp(-abs(d) * 26.0);
        let halo = exp(-max(d, 0.0) * 5.2) * 0.42 * (0.25 + 0.75 * min(open, 1.0)) * (1.0 - smoothstep(0.55, 1.0, length(uv)));
        let line = (1.0 - smoothstep(0.0, 0.016, crack)) + exp(-max(crack, 0.0) * 30.0) * 0.32;
        let inside = 1.0 - smoothstep(-0.012, 0.004, d);
        // Behind the wound: a black hollow with slow burning veins.
        let depth_in = smoothstep(0.0, 0.105, -d);
        let veins = 1.0 - abs(fbm(vec2<f32>(x * 7.0 + sd, y * 4.6 - t * 0.35)) - 0.5) * 7.0;
        let heat = clamp(1.0 - depth_in * 0.95 + max(veins, 0.0) * 0.38, 0.0, 1.0);
        let core = ember_ramp(clamp(heat, 0.0, 1.0)) * (0.30 + 1.05 * heat * heat);
        rgb = core * inside + ember_ramp(0.62) * rim * (1.0 - inside) * 1.1
            + vec3<f32>(1.0, 0.20, 0.02) * halo * 0.55 * (1.0 - inside)
            + ember_ramp(0.58) * line * (1.0 - inside) * 1.1;
        // The first crack is white hot.
        let white = 1.0 - smoothstep(0.06, 0.55, open);
        let pale = vec3<f32>(1.9, 1.95, 2.05) * (inside + exp(-max(d, 0.0) * 20.0) * 0.75 * (1.0 - inside) + line * 0.6);
        rgb = mix(rgb * 1.25, pale, white);
        rgb = rgb * breathe * (1.0 - smoothstep(0.90, 1.0, abs(y))) * (1.0 - smoothstep(0.85, 1.0, abs(uv.x)));
        // Against a bright sky the wound needs a dark bruise around it to be seen.
        a = clamp(inside + rim * 0.7 + line * 0.7 + halo * 1.5 * frame.mood.x, 0.0, 1.0);
        a = a * (1.0 - smoothstep(0.90, 1.0, abs(y))) * (1.0 - smoothstep(0.85, 1.0, abs(uv.x)));
    } else if (kind == V_FLAME) {
        let y = uv.y * 0.5 + 0.5;
        let rise = t * (1.5 + seed * 0.6);
        let sway = (vnoise(vec2<f32>(y * 2.2 - rise, seed * 50.0)) - 0.5) * 0.85 * y;
        let x = uv.x + sway;
        // Two sizes of tongues tear the outline apart, more so towards the top.
        let lick = vnoise(vec2<f32>(x * 2.4 + seed * 30.0, y * 2.2 - rise * 1.3));
        let fork = vnoise(vec2<f32>(x * 6.5 + seed * 70.0, y * 3.6 - rise * 2.1));
        let width = 0.78 * pow(max(1.0 - y, 0.0), 0.62) * smoothstep(-0.25, 0.22, y);
        let f = width * (0.30 + 0.95 * lick) - abs(x) - (0.62 - fork) * 0.62 * y;
        let body = smoothstep(0.0, 0.05, f);
        let heat = clamp(f * 1.9 + (0.75 - y) * 0.42, 0.0, 1.0);
        // Three flat tones, like ink and two washes of colour.
        let h = 0.20 + 0.22 * smoothstep(0.26, 0.31, heat) + 0.24 * smoothstep(0.62, 0.67, heat);
        rgb = ember_ramp(h) * body * strength;
        a = body * 0.90 * clamp(strength, 0.0, 1.0);
    } else if (kind == V_EMBER) {
        let d = length(uv);
        let k = 1.0 - smoothstep(0.35, 1.0, d);
        rgb = ember_ramp(0.72) * k * strength * 1.8;
        a = k * strength;
    } else if (kind == V_ASH) {
        let k = 1.0 - smoothstep(0.55, 1.0, length(uv));
        a = k * strength;
        rgb = vec3<f32>(0.17, 0.18, 0.20) * a;
    } else if (kind == V_GLASS) {
        // Thin film: slanted streaks of sky, dust in the corners. Everything behind stays clear.
        let day = day_at(in.world_pos);
        let wide = in.kind_seed.w;
        var q = in.world_pos.x + in.world_pos.z + in.world_pos.y * 0.62;
        // The panes ring while the ground tears.
        let age = frame.rift.w;
        if (age >= 0.0 && age < 6.0 && frame.flags2.y < 0.5) {
            let ring = smoothstep(0.1, RIFT_TEAR, age) * (1.0 - smoothstep(3.0, 6.0, age));
            q = q + ring * (0.030 * sin(t * 31.0 + in.world_pos.y * 9.0) + 0.018 * sin(t * 47.0 + uv.x * 14.0));
        }
        let streak = smoothstep(0.50, 0.53, vnoise(vec2<f32>(q * 1.5, 3.0))) * 0.6 + smoothstep(0.60, 0.62, vnoise(vec2<f32>(q * 4.3, 9.0))) * 0.4;
        let to_eye = normalize(frame.eye_time.xyz - in.world_pos);
        let n = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), seed > 0.5);
        let fr = 0.08 + 0.92 * pow(1.0 - abs(dot(to_eye, n)), 4.0);
        let corner = smoothstep(0.35, 0.0, min(wide - abs(uv.x), 0.5));
        let film = (0.10 + 0.34 * streak) * (0.5 + 1.2 * fr) * strength;
        a = clamp(film + 0.05 * corner, 0.0, 0.62);
        if (fract(seed * 2.0) > 0.6) {
            // Hit: rays from two points, rings between them, and holes with sharp edges.
            var line = 0.0;
            for (var i = 0; i < 2; i = i + 1) {
                let fi = f32(i);
                let h0 = hash22(vec2<f32>(floor(wide * 50.0) + fi, 4.0 + fi)) - 0.5;
                let o = uv - h0 * vec2<f32>(wide * 1.3, 0.8);
                let d = length(o);
                let ang = atan2(o.y, o.x) * 11.0 / 6.2831853 + vnoise(vec2<f32>(d * 6.0, fi * 9.0)) * 0.7;
                let ray = abs(fract(ang) - 0.5) * 6.2831853 * d / 11.0;
                line = max(line, (1.0 - smoothstep(0.002, 0.007, ray)) * smoothstep(1.1, 0.3, d));
                let ring = abs(d - (0.17 + 0.06 * hash21(vec2<f32>(floor(ang), fi))));
                line = max(line, 1.0 - smoothstep(0.002, 0.006, ring));
                if (d < 0.09 + 0.05 * hash21(vec2<f32>(floor(ang), fi + 5.0))) {
                    discard;
                }
            }
            a = clamp(a + line * 0.45, 0.0, 0.7);
        }
        rgb = mix(vec3<f32>(0.085, 0.088, 0.095), vec3<f32>(0.74, 0.75, 0.76), day) * a;
        a = a * mix(0.6, 0.8, day);
    } else if (kind == V_SHAFT) {
        let k = (uv.y * 0.5 + 0.5) * smoothstep(1.0, 0.9, abs(uv.x));
        let bars = 0.7 + 0.3 * vnoise(vec2<f32>(uv.x * 9.0, seed));
        a = 0.0;
        rgb = vec3<f32>(1.0, 0.96, 0.88) * k * bars * strength;
    } else if (kind == V_STEAM) {
        let n = vnoise(vec2<f32>(uv.x * 1.6 + seed * 40.0 + sin(uv.y * 2.0 + t) * 0.5, uv.y * 1.8 - t * 0.5));
        let k = smoothstep(1.0, 0.1, length(uv)) * smoothstep(0.25, 0.75, n);
        a = k * strength;
        rgb = vec3<f32>(0.66, 0.66, 0.65) * mix(0.55, 1.0, day_at(in.world_pos)) * a;
    } else if (kind == V_DRIP || kind == V_TAP) {
        let pour = kind == V_TAP;
        let x = uv.x + select(0.0, 0.25 * sin(uv.y * 9.0 + t * 21.0), pour);
        let k = select(1.0 - smoothstep(0.6, 1.0, length(uv)), 1.0 - smoothstep(0.5, 0.9, abs(x)), pour);
        a = k * strength * 0.75;
        rgb = vec3<f32>(0.42, 0.44, 0.47) * (0.6 + 0.7 * smoothstep(0.1, 0.5, uv.x)) * a;
    } else if (kind == V_MOTH) {
        a = step(abs(uv.y), 0.25 + 0.75 * abs(uv.x)) * step(abs(uv.x), 0.95) * strength;
        rgb = vec3<f32>(0.34, 0.33, 0.30) * a;
    } else if (kind == V_GLOW) {
        // Lit air around a lamp: adds light, hides nothing.
        let k = pow(clamp(1.0 - length(uv), 0.0, 1.0), 2.2);
        rgb = vec3<f32>(1.0, 0.90, 0.72) * k * strength;
    } else if (kind == V_FLARE) {
        let tall = in.kind_seed.w < 0.66;
        var k = pow(clamp(1.0 - length(uv), 0.0, 1.0), 2.4);
        if (tall) {
            let rays = 0.75 + 0.25 * vnoise(vec2<f32>(uv.x * 4.0, t * 0.25));
            k = exp(-uv.x * uv.x * 7.0) * (1.0 - smoothstep(0.75, 1.0, abs(uv.x))) * smoothstep(1.0, 0.1, uv.y * 0.5 + 0.5) * rays;
        }
        rgb = mix(vec3<f32>(1.0, 0.27, 0.035), vec3<f32>(1.0, 1.02, 1.06), seed) * k * strength;
        // Against daylight a glow alone is washed out, so it also covers a little.
        a = k * strength * 0.55 * day_at(in.world_pos);
    } else if (kind == V_GLINT) {
        // A four-pointed spark, one slow breath every three seconds.
        let beat = select(pow(0.5 + 0.5 * sin(t * 2.1 + seed * 6.2831853), 5.0), 0.45, frame.flags2.y > 0.5);
        let d = length(uv);
        let star = max(exp(-abs(uv.x) * 26.0) * (1.0 - abs(uv.y)), exp(-abs(uv.y) * 26.0) * (1.0 - abs(uv.x)));
        let k = (star * star * 0.9 + exp(-d * d * 60.0)) * smoothstep(1.0, 0.7, d);
        rgb = vec3<f32>(1.15, 1.17, 1.20) * k * strength * (0.18 + 0.95 * beat);
        a = k * strength * 0.3;
    } else if (kind == V_MOTE) {
        let k = 1.0 - smoothstep(0.4, 1.0, length(uv));
        a = k * strength;
        rgb = vec3<f32>(1.1, 1.05, 0.95) * a;
    } else if (kind == V_BIRD) {
        var shape = 0.0;
        if (in.kind_seed.w > 0.5) {
            // Two wings beating: a drawn V that opens and closes.
            let beat = sin(t * (15.0 + 5.0 * seed) + seed * 50.0);
            let x = abs(uv.x);
            let y = uv.y * 1.0 - x * (0.62 * beat + 0.10) + x * x * 0.45;
            let w = 0.20 * (1.0 - x) + 0.02;
            shape = step(abs(y), w) * step(x, 0.98);
            shape = max(shape, step(length(vec2<f32>(uv.x * 2.4, uv.y * 1.5)), 0.42));
        } else {
            // Standing pigeon, bobbing at the crumbs.
            let peck = smoothstep(0.55, 0.9, sin(t * (1.6 + seed) + seed * 60.0));
            let side = select(-1.0, 1.0, seed > 0.5);
            let p = vec2<f32>(uv.x * side, uv.y);
            shape = step(length((p - vec2<f32>(-0.05, -0.12)) * vec2<f32>(1.35, 2.0)), 0.75);
            let head = vec2<f32>(0.46 + 0.16 * peck, 0.52 - 0.95 * peck);
            shape = max(shape, step(length((p - head) * vec2<f32>(1.0, 1.2)), 0.24));
            shape = max(shape, step(abs(p.y + 0.02 + (p.x + 0.7) * 0.25), 0.12) * step(p.x, -0.3) * step(-0.98, p.x));
            shape = max(shape, step(abs(abs(p.x) - 0.10), 0.03) * step(p.y, -0.4));
        }
        a = shape * strength;
        rgb = mix(vec3<f32>(0.020, 0.021, 0.024), vec3<f32>(0.085, 0.086, 0.090), day_at(in.world_pos)) * a;
    } else if (kind == V_PAPER) {
        let e = 1.0 - max(abs(uv.x), abs(uv.y));
        let text = step(0.5, fract(uv.y * 5.5)) * step(0.30, vnoise(vec2<f32>(uv.x * 9.0, floor(uv.y * 5.5) + seed * 50.0)));
        let tone = mix(0.62, 0.20, max(text * step(0.14, e) * 0.8, step(e, 0.07)));
        a = strength;
        rgb = vec3<f32>(1.0, 0.99, 0.95) * tone * mix(0.42, 1.0, day_at(in.world_pos)) * a;
    } else if (kind == V_STONE) {
        // Broken paving: a few flat facets and a thick contour.
        let turn = (atan2(uv.y, uv.x) / 6.2831853 + 1.0) * 6.0;
        let k = floor(turn) % 6.0;
        let n = (k + 1.0) % 6.0;
        let a0 = (k + 0.5 * hash21(vec2<f32>(k, seed * 31.0))) * 1.0471976;
        let a1 = (n + 0.5 * hash21(vec2<f32>(n, seed * 31.0))) * 1.0471976;
        let p0 = vec2<f32>(cos(a0), sin(a0)) * (0.55 + 0.42 * hash21(vec2<f32>(k, seed * 60.0)));
        let p1 = vec2<f32>(cos(a1), sin(a1)) * (0.55 + 0.42 * hash21(vec2<f32>(n, seed * 60.0)));
        // Distance to the straight edge between two corners.
        let along = normalize(p1 - p0);
        let edge = 1.0;
        let d = 1.0 - dot(uv - p0, vec2<f32>(-along.y, along.x));
        let facet = hash21(vec2<f32>(floor(k * 0.5), seed * 90.0));
        let lit = 0.035 + 0.06 * facet + 0.03 * smoothstep(-0.2, 0.4, uv.y);
        a = step(d, edge);
        let line = step(edge - 0.10, d);
        rgb = vec3<f32>(1.0, 1.0, 1.03) * lit * mix(1.0, 2.1, day_at(in.world_pos)) * (1.0 - 0.93 * line);
        rgb = (rgb + vec3<f32>(0.5, 0.11, 0.01) * smoothstep(0.1, -0.7, uv.y) * (1.0 - line) * 0.35) * a;
    } else {
        let d = length(uv);
        let n = fbm(uv * vec2<f32>(2.6, 1.3) + vec2<f32>(seed * 40.0 + t * 0.08, seed * 21.0 - t * 0.03));
        let k = smoothstep(1.0, 0.15, d) * smoothstep(0.30, 0.72, n);
        a = k * strength;
        if (kind == V_MIST) {
            rgb = vec3<f32>(0.105, 0.120, 0.150) * a;
        } else if (kind == V_DUST) {
            rgb = mix(vec3<f32>(0.13, 0.128, 0.124), vec3<f32>(0.55, 0.54, 0.51), day_at(in.world_pos)) * a;
        } else {
            rgb = vec3<f32>(0.012, 0.012, 0.014) * a;
        }
    }
    if (frame.flags.y < 0.5) {
        rgb = vec3<f32>(luma_of(rgb));
    }
    return vec4<f32>(rgb, a) * vis;
}
