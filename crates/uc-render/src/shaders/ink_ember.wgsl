// Ink & Ember world shading. Surfaces are drawn by formula, so nothing is loaded from disk.
// Texture coordinates are always metres on the surface: ink strokes stay put when the camera moves.

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;
@group(1) @binding(0)
var moon_shadow: texture_depth_2d;
@group(1) @binding(1)
var cube_shadow: texture_depth_2d;
@group(1) @binding(2)
var shadow_samp: sampler_comparison;

// Keep in step with `surfaces::Surface` on the CPU side.
const S_PLAIN: i32 = 0;
const S_COBBLE: i32 = 1;
const S_WALL: i32 = 2;
const S_DRESSED: i32 = 3;
const S_TIMBER: i32 = 4;
const S_METAL: i32 = 5;
const S_CLOTH: i32 = 6;
const S_OIL: i32 = 7;
const S_SANDBAG: i32 = 8;
const S_LAMP: i32 = 9;
const S_ROOF: i32 = 10;
const S_RIFTROCK: i32 = 11;
const S_CHARACTER: i32 = 12;
const S_WINDOW: i32 = 13;
const S_RUBBLE: i32 = 14;
const S_PLASTER: i32 = 15;
const S_CRATE: i32 = 16;
const S_GATE: i32 = 17;
const S_SKYLINE: i32 = 18;
const S_BARREL: i32 = 19;
// The modern city.
const S_ASPHALT: i32 = 20;
const S_CONCRETE: i32 = 21;
const S_PAVING: i32 = 22;
const S_CORRUGATED: i32 = 23;
const S_SHUTTER: i32 = 24;
const S_FACADE: i32 = 25;
const S_TOWER: i32 = 26;
const S_BULWARK: i32 = 27;
const S_STEELDOOR: i32 = 28;
const S_BLASTDOOR: i32 = 29;
const S_GIRDER: i32 = 30;
const S_DRUM: i32 = 31;
const S_CARPAINT: i32 = 32;
const S_PANE: i32 = 33;
const S_MESH: i32 = 34;
const S_MARK: i32 = 35;
const S_SIGN: i32 = 36;
const S_BEACON: i32 = 37;
const S_OFFICE: i32 = 38;
const S_TILE: i32 = 39;
const S_GRASS: i32 = 40;
const S_BALLAST: i32 = 41;
const S_WATER: i32 = 42;
const S_FIELD: i32 = 43;
const S_CHINA: i32 = 44;
const S_CHECKER: i32 = 45;
const S_GLAZEDDOOR: i32 = 46;
const S_ROOMWALL: i32 = 47;
const S_ROOMFLOOR: i32 = 48;
const S_PANELDOOR: i32 = 49;
const S_HANGING: i32 = 50;
const S_SWING: i32 = 51;
const S_SWINGLAMP: i32 = 52;

// True for a box of the level itself, false for set dressing (ids from 100 up).
var<private> level_box: bool = false;
// Room this pixel belongs to (-1: outside), and its third vector, see FrameUniforms.
var<private> room_id: i32 = -1;
var<private> room_kind: vec4<f32> = vec4<f32>(0.0);
// Height above the floor of that room.
var<private> room_y: f32 = 0.0;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

struct InstanceIn {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(6) norm_0: vec4<f32>,
    @location(7) norm_1: vec4<f32>,
    @location(8) norm_2: vec4<f32>,
    @location(9) base_color_ember: vec4<f32>,
    // x: material id, y: surface kind, z: seed 0..1, w: 1 when the mesh is a unit shape
    @location(10) mat_meta: vec4<f32>,
}

struct VertexOut {
    // Must come out bit-equal to the depth pass in shadow.wgsl.
    @invariant @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) tex_pos: vec3<f32>,
    @location(3) tex_normal: vec3<f32>,
    @location(4) @interpolate(flat) base_ember: vec4<f32>,
    @location(5) @interpolate(flat) mat_meta: vec4<f32>,
    @location(6) @interpolate(flat) dims: vec3<f32>,
}

struct FragmentOut {
    // a: how much of the pixel is its own light (keeps ink and fog off it, feeds the bloom)
    @location(0) lit_color: vec4<f32>,
    @location(1) normal_mat: vec4<f32>,
}

// Every moving part of every character on screen. A whole body is one draw: each vertex knows
// its part, each body knows where its parts start.
@group(2) @binding(0)
var<storage, read> body_parts: array<InstanceIn>;

@vertex
fn vs_main(v: VertexIn, inst: InstanceIn) -> VertexOut {
    return place(v, inst);
}

@vertex
fn vs_body(v: VertexIn, @location(2) first: u32, @location(3) part: u32) -> VertexOut {
    return place(v, body_parts[first + part]);
}

fn place(v: VertexIn, inst: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let norm_mat = mat3x3<f32>(inst.norm_0.xyz, inst.norm_1.xyz, inst.norm_2.xyz);
    var world_p = model * vec4<f32>(v.position, 1.0);
    let world_n = normalize(norm_mat * v.normal);
    let dims = vec3<f32>(length(inst.model_0.xyz), length(inst.model_1.xyz), length(inst.model_2.xyz));

    let kind = i32(inst.mat_meta.y + 0.5);
    let in_world = kind == S_COBBLE || kind == S_WALL || kind == S_DRESSED || kind == S_PLASTER
        || kind == S_ASPHALT || kind == S_CONCRETE || kind == S_PAVING || kind == S_BULWARK
        || kind == S_TILE || kind == S_GRASS || kind == S_WATER || kind == S_FIELD || kind == S_CHECKER || kind == S_ROOMWALL || kind == S_ROOMFLOOR;

    if (kind == S_CHINA && frame.rift.w >= 0.0 && frame.rift.w < 4.5) {
        // Cups tremble on their saucers while the air is being torn. Not in the depth pass, so
        // nothing has to match.
        let amp = 0.0045 * sin(3.14159 * frame.rift.w / 4.5);
        let t = frame.eye_time.w;
        let q = inst.mat_meta.z * 40.0 + inst.model_3.x * 3.0;
        world_p = world_p + vec4<f32>(sin(t * 57.0 + q), 0.7 * abs(sin(t * 41.0 + q)), sin(t * 63.0 + q * 1.7), 0.0) * amp;
    }

    if (kind == S_HANGING) {
        // Cloth on a line: its lower edge moves, more where the wind gets in.
        let t = frame.eye_time.w;
        let low = 0.5 - 0.5 * v.position.y;
        let q = inst.model_3.x * 1.3 + inst.model_3.z * 1.9;
        let push = (sin(t * 0.9 + q) + 0.5 * sin(t * 1.7 + q * 2.3 + v.position.x)) * 0.045 * min(dims.y * 2.0, 1.2);
        let across = select(inst.model_2.xyz / max(dims.z, 0.0001), inst.model_0.xyz / max(dims.x, 0.0001), dims.x < dims.z);
        world_p = world_p + vec4<f32>(across * push * low * low, 0.0);
    } else if (kind == S_SWING || kind == S_SWINGLAMP) {
        // Lamp on a cord. Same line as `vfx::sway`, so that its light moves with it.
        let t = frame.eye_time.w;
        let amp = 0.012 + 0.075 * (1.0 - frame.mood.x);
        let q = inst.model_3.x * 1.7 + inst.model_3.z * 2.3;
        let cord = max(-inst.base_color_ember.w - world_p.y, 0.0);
        world_p = world_p + vec4<f32>(sin(t * 1.55 + q), 0.0, 0.45 * sin(t * 1.17 + q * 2.0), 0.0) * amp * cord;
    }

    var out: VertexOut;
    out.clip_pos = frame.view_proj * world_p;
    out.world_pos = world_p.xyz;
    out.world_normal = world_n;
    out.tex_pos = select(v.position * dims, world_p.xyz, in_world);
    out.tex_normal = select(v.normal, world_n, in_world);
    out.base_ember = inst.base_color_ember;
    out.mat_meta = inst.mat_meta;
    out.dims = dims;
    return out;
}

struct Surf {
    // brightness multiplier of the base colour
    tone: f32,
    // slope of the surface along u and v
    grad: vec2<f32>,
    // 0..1 black ink drawn on the surface
    ink: f32,
    gloss: f32,
    // 0..1 dim light from behind a window
    glow: f32,
}

struct Blocks {
    id: vec2<f32>,
    // distance to the nearest joint in metres
    d: f32,
    // direction towards that joint
    dir: vec2<f32>,
}

// Coursed masonry with uneven block widths.
fn blocks(uv: vec2<f32>, w: f32, h: f32) -> Blocks {
    let row = floor(uv.y / h);
    let fv = uv.y / h - row;
    let x = uv.x / w + hash21(vec2<f32>(row, 17.0)) * 7.0;
    var cell = floor(x);
    let j0 = (hash21(vec2<f32>(cell, row)) - 0.5) * 0.5;
    let j1 = (hash21(vec2<f32>(cell + 1.0, row)) - 0.5) * 0.5;
    var left = cell + j0;
    var right = cell + 1.0 + j1;
    if (x < left) {
        right = left;
        cell = cell - 1.0;
        left = cell + (hash21(vec2<f32>(cell, row)) - 0.5) * 0.5;
    } else if (x > right) {
        left = right;
        cell = cell + 1.0;
        right = cell + 1.0 + (hash21(vec2<f32>(cell + 1.0, row)) - 0.5) * 0.5;
    }
    var b: Blocks;
    b.id = vec2<f32>(cell, row);
    let dl = (x - left) * w;
    let dr = (right - x) * w;
    let dd = fv * h;
    let du = (1.0 - fv) * h;
    let dx = min(dl, dr);
    let dy = min(dd, du);
    let dir_x = select(1.0, -1.0, dl < dr);
    let dir_y = select(1.0, -1.0, dd < du);
    // Rounded corners: treat the last few centimetres as a circle.
    let r = 0.05;
    let c = max(vec2<f32>(r - dx, r - dy), vec2<f32>(0.0));
    if (c.x > 0.0 && c.y > 0.0) {
        b.d = r - length(c);
        b.dir = normalize(vec2<f32>(c.x * dir_x, c.y * dir_y));
    } else if (dx < dy) {
        b.d = dx;
        b.dir = vec2<f32>(dir_x, 0.0);
    } else {
        b.d = dy;
        b.dir = vec2<f32>(0.0, dir_y);
    }
    return b;
}

fn ink_line(d: f32, half_w: f32, px: f32) -> f32 {
    // Line coverage that fades instead of shimmering once it is thinner than a pixel.
    let aa = max(px, 0.0015);
    return (1.0 - smoothstep(half_w - aa * 0.5, half_w + aa, d)) * clamp(half_w * 2.6 / aa, 0.0, 1.0);
}

fn s_masonry(uv_in: vec2<f32>, px: f32, w: f32, h: f32, rough: f32) -> Surf {
    let warp = vec2<f32>(vnoise(uv_in * 2.3), vnoise(uv_in * 2.3 + 31.0)) - 0.5;
    let uv = uv_in + warp * 0.055 * rough;
    let b = blocks(uv, w, h);
    let hb = hash21(b.id + 3.0);
    let grain = vnoise(uv_in * 21.0);
    let blotch = vnoise(uv_in * 5.0 + hb * 40.0);
    var s: Surf;
    s.tone = 0.66 + 0.52 * hb + (blotch - 0.5) * 0.34 + (grain - 0.5) * 0.20;
    let joint = 0.005 + 0.011 * vnoise(uv_in * 3.1 + 9.0);
    s.ink = ink_line(b.d, joint, px) * 0.94;
    // Chipped bevel and a slightly tilted face for every stone.
    let bevel = 1.0 - smoothstep(joint, joint + 0.045, b.d);
    let tilt = (hash22(b.id) - 0.5) * 0.26;
    let near = clamp(1.0 - px * 14.0, 0.0, 1.0);
    s.grad = b.dir * bevel * -0.95 * near + tilt + (vec2<f32>(grain, vnoise(uv_in * 21.0 + 50.0)) - 0.5) * 0.5 * near;
    // Hairline cracks across some stones.
    let crack = abs(vnoise(uv_in * 3.7 + hb * 90.0) - 0.5);
    s.ink = max(s.ink, ink_line(crack, 0.006, px * 3.7) * step(0.74, hb) * 0.8);
    // Pick marks and pits, visible from up close.
    let pits = vnoise(uv_in * vec2<f32>(71.0, 88.0) + vec2<f32>(uv_in.y * 23.0, uv_in.x * 17.0));
    s.ink = max(s.ink, smoothstep(0.80, 0.90, pits) * 0.42 * clamp(1.0 - px * 45.0, 0.0, 1.0));
    s.gloss = 0.10 + 0.10 * hb;
    return s;
}

fn s_cobble(uv: vec2<f32>, px: f32) -> Surf {
    let sz = vec2<f32>(0.205, 0.165);
    let p = uv / sz;
    let ip = floor(p);
    let fp = fract(p);
    var d1 = 9.0;
    var d2 = 9.0;
    var id = vec2<f32>(0.0);
    var v1 = vec2<f32>(0.0);
    for (var j: i32 = -1; j <= 1; j = j + 1) {
        for (var i: i32 = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            var o = hash22(ip + g) * 0.40 + 0.30;
            // Running bond, so the street reads as laid by hand and not as gravel.
            o.x = o.x + 0.5 * (abs(ip.y + g.y) % 2.0) - 0.25;
            let r = g + o - fp;
            let q = abs(r);
            // Between round and square distance: worn setts.
            let d = max(q.x, q.y) * 0.72 + length(r) * 0.28;
            if (d < d1) {
                d2 = d1;
                d1 = d;
                id = ip + g;
                v1 = r;
            } else if (d < d2) {
                d2 = d;
            }
        }
    }
    let edge = (d2 - d1) * 0.09;
    let hb = hash21(id + 11.0);
    let grain = vnoise(uv * 26.0);
    var s: Surf;
    let near = clamp(1.0 - px * 11.0, 0.0, 1.0);
    s.tone = mix(0.80, 0.52 + 0.58 * hb + (grain - 0.5) * 0.24, 0.25 + 0.75 * near);
    s.ink = ink_line(edge, 0.008 + 0.006 * hb, px) * 0.95;
    s.grad = (v1 * -0.62 * smoothstep(0.06, 0.55, d1) + (hash22(id) - 0.5) * 0.24) * near;
    s.gloss = 0.42 + 0.22 * hb;

    // Mud between and over the stones, then standing water in the low spots.
    let mud = smoothstep(0.56, 0.74, fbm(uv * 0.55 + 20.0));
    s.tone = mix(s.tone, 0.42 + 0.22 * grain, mud * 0.8);
    s.ink = s.ink * (1.0 - mud * 0.75);
    s.grad = s.grad * (1.0 - mud * 0.6);
    s.gloss = mix(s.gloss, 0.28, mud);
    let low = fbm(uv * 0.42 + 71.0) + (d1 - 0.35) * 0.10;
    let water = smoothstep(0.585, 0.615, low);
    s.tone = mix(s.tone, 0.13, water);
    s.grad = s.grad + vec2<f32>(vnoise(uv * 9.0) - 0.5, vnoise(uv * 9.0 + 40.0) - 0.5) * 0.05 * water;
    s.ink = s.ink * (1.0 - water * 0.85);
    s.grad = s.grad * (1.0 - water);
    s.gloss = mix(s.gloss, 1.0, water);
    return s;
}

// uv.y runs along the grain. dims are half sizes across and along the board face.
fn s_planks(uv: vec2<f32>, half: vec2<f32>, unit: bool, px: f32, seed: f32) -> Surf {
    var n = 1.0;
    var w = 0.17;
    var u0 = uv.x;
    if (unit) {
        n = max(1.0, round(half.x * 2.0 / 0.19));
        w = half.x * 2.0 / n;
        u0 = uv.x + half.x;
    }
    let col = floor(u0 / w);
    let fu = u0 - col * w;
    let hb = hash21(vec2<f32>(col, seed * 57.0));
    let edge = min(fu, w - fu);
    let along = uv.y + hb * 9.0;
    let knots = vnoise(vec2<f32>(u0 * 6.0, along * 1.3));
    let fibre = vnoise(vec2<f32>(u0 * 70.0 + knots * 5.0, along * 2.2));
    let streak = abs(fract(u0 * 19.0 + knots * 3.4 + hb) - 0.5);
    var s: Surf;
    s.tone = 0.60 + 0.42 * hb + (fibre - 0.5) * 0.42;
    s.ink = 0.0;
    if (n > 1.5 || !unit) {
        s.ink = ink_line(edge, 0.007, px);
    }
    let near = clamp(1.0 - px * 26.0, 0.0, 1.0);
    s.ink = max(s.ink, (1.0 - smoothstep(0.03, 0.10, streak)) * 0.55 * near * smoothstep(0.35, 0.7, fibre + 0.2));
    s.grad = vec2<f32>((fibre - 0.5) * 0.7 * near + sign(fu - w * 0.5) * (1.0 - smoothstep(0.0, 0.02, edge)) * 0.8, 0.0);
    // Split board ends.
    if (unit) {
        let e = half.y - abs(uv.y);
        s.tone = s.tone * mix(0.62, 1.0, smoothstep(0.0, 0.16, e + (fibre - 0.5) * 0.12));
    }
    s.gloss = 0.08;
    return s;
}

fn s_crate(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32) -> Surf {
    var s = s_planks(uv, half, true, px, seed);
    let e2 = half - abs(uv);
    let e = min(e2.x, e2.y);
    let fw = 0.095;
    let len = max(length(half), 0.01);
    // One diagonal brace.
    let diag = abs(uv.x * half.y - uv.y * half.x) / len;
    let on_brace = diag < 0.055 && e > fw;
    if (e < fw || on_brace) {
        var g = uv;
        if (e2.y < e2.x && !on_brace) {
            g = uv.yx;
        }
        s = s_planks(vec2<f32>(g.x * 0.5, g.y), vec2<f32>(0.1, 9.0), false, px, seed + 0.37);
        s.ink = s.ink * 0.35;
        s.tone = s.tone * 1.16;
    }
    s.ink = max(s.ink, ink_line(abs(e - fw), 0.006, px));
    if (e > fw) {
        s.ink = max(s.ink, ink_line(abs(diag - 0.055), 0.005, px));
    }
    // Nail heads at the corners.
    let nail = length(e2 - vec2<f32>(fw * 0.5));
    s.ink = max(s.ink, ink_line(nail, 0.012, px));
    return s;
}

fn s_metal(uv: vec2<f32>, px: f32) -> Surf {
    let rust = fbm(uv * 3.1);
    let pit = vnoise(uv * 38.0);
    var s: Surf;
    let near = clamp(1.0 - px * 20.0, 0.0, 1.0);
    s.tone = 0.80 + (rust - 0.5) * 0.9 + (pit - 0.5) * 0.28 * near;
    s.ink = smoothstep(0.66, 0.80, rust) * 0.45;
    s.grad = (vec2<f32>(pit, vnoise(uv * 38.0 + 9.0)) - 0.5) * 0.5 * near;
    s.gloss = mix(0.66, 0.16, smoothstep(0.42, 0.62, rust));
    return s;
}

fn s_cloth(uv: vec2<f32>, px: f32, amp: f32) -> Surf {
    let near = clamp(1.0 - px * 30.0, 0.0, 1.0);
    let fold = vnoise(vec2<f32>(uv.x * 5.5, uv.y * 0.9));
    let fold2 = vnoise(vec2<f32>(uv.x * 5.5 + 0.35, uv.y * 0.9));
    let weave = vnoise(uv * vec2<f32>(60.0, 44.0));
    let stain = fbm(uv * 1.4 + 5.0);
    var s: Surf;
    s.tone = 0.86 + (fold - 0.5) * 0.34 + (weave - 0.5) * 0.20 * near - smoothstep(0.55, 0.8, stain) * 0.28;
    s.ink = 0.0;
    s.grad = vec2<f32>((fold2 - fold) * 2.6 * amp, 0.0);
    s.gloss = 0.04;
    return s;
}

fn s_plaster(uv: vec2<f32>, px: f32) -> Surf {
    let a = fbm(uv * 0.9 + 13.0);
    let fine = vnoise(uv * 17.0);
    let bare = smoothstep(0.575, 0.60, a + (fine - 0.5) * 0.05);
    var s: Surf;
    s.tone = 1.08 + (vnoise(uv * 2.2) - 0.5) * 0.34 + (fine - 0.5) * 0.12;
    s.grad = (vec2<f32>(fine, vnoise(uv * 17.0 + 8.0)) - 0.5) * 0.25;
    s.gloss = 0.05;
    let crack = abs(vnoise(uv * 1.9 + 40.0) - 0.5);
    s.ink = ink_line(crack, 0.0045, px * 1.9) * 0.75;
    if (bare > 0.0) {
        let m = s_masonry(uv, px, 0.34, 0.13, 1.0);
        s.tone = mix(s.tone, m.tone * 0.66, bare);
        s.ink = mix(s.ink, m.ink, bare);
        s.grad = mix(s.grad, m.grad, bare);
        // Broken lip of the plaster.
        s.ink = max(s.ink, bare * (1.0 - bare) * 3.0);
    }
    return s;
}

fn s_roof(uv: vec2<f32>, px: f32) -> Surf {
    let h = 0.24;
    let row = floor(uv.y / h);
    let fv = fract(uv.y / h);
    let x = uv.x / 0.21 + 0.5 * (abs(row) % 2.0);
    let col = floor(x);
    let fu = fract(x) - 0.5;
    let hb = hash21(vec2<f32>(col, row));
    let lip = 0.10 + 0.10 * hb + fu * fu * 0.55;
    var s: Surf;
    s.tone = 0.55 + 0.55 * hb;
    s.ink = max(1.0 - smoothstep(lip * 0.5, lip, fv), ink_line(0.105 - abs(fu) * 0.21, 0.006, px));
    s.ink = s.ink * clamp(0.16 / max(px, 0.001) * 0.2, 0.0, 0.9);
    s.grad = vec2<f32>(fu * 0.3, (hb - 0.5) * 0.4);
    s.gloss = 0.30;
    return s;
}

fn s_sandbag(uv: vec2<f32>, px: f32) -> Surf {
    let h = 0.23;
    let w = 0.52;
    let row = floor(uv.y / h);
    let x = uv.x / w + 0.5 * (abs(row) % 2.0) + (hash21(vec2<f32>(row, 5.0)) - 0.5) * 0.2;
    let col = floor(x);
    let q = vec2<f32>((fract(x) - 0.5) * 2.0, (fract(uv.y / h) - 0.5) * 2.0);
    let q4 = q * q * q * q;
    let r = q4.x * q.x * q.x + q4.y;
    let hb = hash21(vec2<f32>(col, row));
    let weave = vnoise(uv * 48.0);
    var s: Surf;
    s.tone = 0.74 + 0.40 * hb + (weave - 0.5) * 0.24;
    s.ink = smoothstep(0.62, 0.95, r);
    s.grad = vec2<f32>(-q.x * 0.35, -q.y * 0.95);
    s.gloss = 0.03;
    return s;
}

fn s_window(uv: vec2<f32>, half: vec2<f32>, px: f32) -> Surf {
    // Small leaded panes, a few of them broken out.
    let g = vec2<f32>(0.155, 0.19);
    let p = uv / g + 100.5;
    let id = floor(p);
    let f = abs(fract(p) - 0.5) * 2.0;
    let edge = min((1.0 - f.x) * g.x, (1.0 - f.y) * g.y) * 0.5;
    let hb = hash21(id + floor(half * 31.0));
    var s: Surf;
    s.tone = 0.30 + 0.45 * hb;
    s.gloss = 0.95;
    if (hb < 0.24) {
        s.tone = 0.02;
        s.gloss = 0.0;
    }
    s.ink = ink_line(edge, 0.010, px);
    s.grad = (hash22(id) - 0.5) * 0.18;
    return s;
}

// ---- The modern city ----

fn rect_d(p: vec2<f32>, h: vec2<f32>) -> f32 {
    let q = abs(p) - h;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

fn seg_d(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let e = b - a;
    let k = clamp(dot(p - a, e) / max(dot(e, e), 0.0001), 0.0, 1.0);
    return length(p - a - e * k);
}

fn s_asphalt(uv: vec2<f32>, px: f32) -> Surf {
    let near = clamp(1.0 - px * 26.0, 0.0, 1.0);
    let grit = vnoise(uv * 85.0);
    let worn = fbm(uv * 0.6 + 4.0);
    var s: Surf;
    s.tone = 0.62 + (worn - 0.5) * 0.40 + (grit - 0.5) * 0.34 * near;
    s.grad = (vec2<f32>(grit, vnoise(uv * 85.0 + 31.0)) - 0.5) * 0.42 * near;
    s.gloss = 0.44;
    // Road crews cut square holes and fill them again.
    let pc = floor(uv / 3.4);
    let ph = hash21(pc + 60.0);
    let pd = rect_d(fract(uv / 3.4) * 3.4 - vec2<f32>(1.7) - (hash22(pc) - 0.5) * 0.8, vec2<f32>(0.45, 0.35) + hash22(pc + 9.0) * 0.6);
    if (ph > 0.66) {
        let inside = 1.0 - smoothstep(-0.01, 0.01, pd);
        s.tone = mix(s.tone, 0.40 + 0.16 * hash21(pc + 5.0) + (grit - 0.5) * 0.18 * near, inside);
        s.ink = ink_line(abs(pd + (vnoise(uv * 8.0) - 0.5) * 0.03), 0.010, px) * 0.9;
    }
    // Long cracks with finer ones crawling off them.
    let w = uv + (vec2<f32>(vnoise(uv * 3.0), vnoise(uv * 3.0 + 17.0)) - 0.5) * 0.30;
    let big = abs(vnoise(w * 0.55 + 8.0) - 0.5) + 0.02 * smoothstep(0.42, 0.62, vnoise(uv * 0.9 + 70.0));
    let fine = abs(vnoise(w * 1.7 + 51.0) - 0.5);
    let area = smoothstep(0.42, 0.60, fbm(uv * 0.33 + 90.0));
    s.ink = max(s.ink, ink_line(big, 0.0030, px * 0.55) * 0.85 * smoothstep(0.30, 0.45, worn));
    s.ink = max(s.ink, ink_line(fine, 0.0050, px * 1.7) * 0.7 * area);
    // Dust and grit, then standing water in the dips.
    let dirt = smoothstep(0.56, 0.74, fbm(uv * 0.55 + 20.0));
    s.tone = mix(s.tone, 0.66 + 0.2 * (grit - 0.5), dirt * 0.45);
    let low = fbm(uv * 0.40 + 71.0);
    let away = smoothstep(0.03, 0.16, px);
    let water = smoothstep(0.600, 0.622, low) * (1.0 - away);
    s.tone = mix(s.tone * mix(1.0, 0.66, smoothstep(0.55, 0.60, low)), 0.13, water);
    s.ink = s.ink * (1.0 - water * 0.85);
    s.grad = s.grad * (1.0 - water) + vec2<f32>(vnoise(uv * 9.0) - 0.5, vnoise(uv * 9.0 + 40.0) - 0.5) * 0.05 * water;
    s.gloss = mix(s.gloss, 1.0, water);
    s.tone = mix(s.tone, 0.60, away * 0.85);
    s.ink = s.ink * (1.0 - away);
    return s;
}

// Rough cast face shared by walls, blocks and the city wall.
fn concrete_skin(uv: vec2<f32>, px: f32) -> Surf {
    let near = clamp(1.0 - px * 16.0, 0.0, 1.0);
    let fine = vnoise(uv * 23.0);
    let cloud = fbm(uv * 0.8 + 11.0);
    var s: Surf;
    s.tone = 1.02 + (cloud - 0.5) * 0.44 + (fine - 0.5) * 0.14 * near;
    s.grad = (vec2<f32>(fine, vnoise(uv * 23.0 + 50.0)) - 0.5) * 0.26 * near;
    s.gloss = 0.10;
    let pits = vnoise(uv * vec2<f32>(57.0, 61.0) + 8.0);
    s.ink = smoothstep(0.83, 0.91, pits) * 0.5 * clamp(1.0 - px * 40.0, 0.0, 1.0);
    let crack = abs(vnoise(uv * 0.9 + (vnoise(uv * 5.0) - 0.5) * 0.3 + 33.0) - 0.5);
    s.ink = max(s.ink, ink_line(crack, 0.0045, px * 0.9) * 0.9 * smoothstep(0.50, 0.62, cloud));
    return s;
}

// Cast wall: big formwork panels with joints, tie holes, run-off streaks and bare rebar.
fn s_concrete(uv: vec2<f32>, px: f32) -> Surf {
    var s = concrete_skin(uv, px);
    let cs = vec2<f32>(2.4, 1.32);
    let id = floor(uv / cs);
    let f = fract(uv / cs) * cs;
    let hb = hash21(id + 3.0);
    s.tone = s.tone * (0.84 + 0.30 * hb);
    let e = min(f, cs - f);
    let d = min(e.x, e.y);
    s.ink = max(s.ink, ink_line(d, 0.011, px) * 0.92);
    let near = clamp(1.0 - px * 12.0, 0.0, 1.0);
    if (e.x < e.y) {
        s.grad.x = s.grad.x + sign(f.x - cs.x * 0.5) * (1.0 - smoothstep(0.011, 0.045, d)) * near;
    } else {
        s.grad.y = s.grad.y + sign(f.y - cs.y * 0.5) * (1.0 - smoothstep(0.011, 0.045, d)) * near;
    }
    // Tie holes left by the formwork.
    let tie = length(abs(f - cs * 0.5) - vec2<f32>(0.62, 0.36));
    s.ink = max(s.ink, ink_line(tie, 0.026, px) * 0.95);
    // Dirt runs down from every joint.
    let run = vnoise(vec2<f32>(uv.x * 9.0, id.y * 7.0)) * vnoise(vec2<f32>(uv.x * 2.1, 3.0));
    s.tone = s.tone * (1.0 - 0.55 * smoothstep(0.30, 0.62, run) * smoothstep(0.0, 1.0, f.y / cs.y));
    // Smoother, lighter panels poured later over old damage.
    if (hb > 0.86) {
        let q = rect_d(f - cs * vec2<f32>(0.5, 0.48), cs * vec2<f32>(0.30, 0.31)) + (vnoise(uv * 5.0) - 0.5) * 0.07;
        s.tone = mix(s.tone, 1.32, (1.0 - smoothstep(-0.01, 0.01, q)) * 0.8);
        s.ink = max(s.ink, ink_line(abs(q), 0.007, px) * 0.75);
    } else if (hb < 0.15) {
        // Cover blown off: a dark hollow with the bars showing.
        let q = length((f - cs * 0.5) / vec2<f32>(0.75, 0.42)) + (fbm(uv * 3.2) - 0.5) * 1.1;
        let hole = 1.0 - smoothstep(0.62, 0.67, q);
        let bar = min(abs(fract(uv.x / 0.17) - 0.5) * 0.17, abs(fract(uv.y / 0.21) - 0.5) * 0.21);
        s.tone = mix(s.tone, select(0.36, 0.95, bar < 0.012 && px < 0.03), hole);
        s.ink = max(s.ink * (1.0 - hole), ink_line(abs(q - 0.645) * 0.45, 0.010, px));
    }
    return s;
}

fn s_paving(uv: vec2<f32>, px: f32) -> Surf {
    var s = concrete_skin(uv * 1.3, px);
    let sz = 0.5;
    let p = uv / sz + vec2<f32>(0.5 * (abs(floor(uv.y / sz)) % 2.0), 0.0);
    let id = floor(p);
    let f = (fract(p) - 0.5) * sz;
    let e = sz * 0.5 - max(abs(f.x), abs(f.y));
    let hb = hash21(id + 2.0);
    let near = clamp(1.0 - px * 14.0, 0.0, 1.0);
    s.tone = s.tone * (0.66 + 0.30 * hb);
    s.ink = max(s.ink, ink_line(e, 0.007, px) * 0.9);
    s.grad = s.grad + (hash22(id) - 0.5) * 0.22 * near;
    if (hb > 0.90) {
        s.tone = s.tone * 0.45;
    }
    let split = abs(vnoise(uv * 2.3 + hb * 50.0) - 0.5);
    s.ink = max(s.ink, ink_line(split, 0.008, px * 2.3) * step(0.62, hb) * 0.85);
    s.gloss = 0.36 + 0.2 * hb;
    return s;
}

// Rolled sheets. `pitch` is the width of one wave.
fn s_sheet(uv: vec2<f32>, px: f32, pitch: f32, seed: f32) -> Surf {
    var s = s_metal(uv + seed * 13.0, px);
    let near = clamp(1.4 - px / pitch * 3.2, 0.0, 1.0);
    let a = uv.x / pitch * 6.2831853;
    s.grad.x = s.grad.x + cos(a) * 0.85 * near;
    s.tone = s.tone * (0.92 + 0.22 * sin(a) * near);
    s.ink = max(s.ink, smoothstep(0.80, 0.98, -sin(a)) * 0.62 * near);
    return s;
}

fn s_corrugated(uv: vec2<f32>, px: f32, seed: f32) -> Surf {
    var s = s_sheet(uv, px, 0.085, seed);
    // Separate sheets, lapped and nailed, some newer than others.
    let c = vec2<f32>(0.92, 1.75);
    let col = floor(uv.x / c.x);
    let y = uv.y + hash21(vec2<f32>(col, seed * 31.0)) * 1.2;
    let id = vec2<f32>(col, floor(y / c.y));
    let hb = hash21(id + seed * 19.0);
    let fx = fract(uv.x / c.x) * c.x;
    let fy = fract(y / c.y) * c.y;
    s.tone = s.tone * (0.62 + 0.72 * hb);
    s.ink = max(s.ink, ink_line(min(fx, fy), 0.010, px));
    s.tone = s.tone * (1.0 - 0.35 * smoothstep(0.45, 0.85, vnoise(vec2<f32>(uv.x * 7.0, y * 0.6))));
    let nail = length(vec2<f32>(abs(fract(uv.x / 0.23) - 0.5) * 0.23, abs(fy - 0.07)));
    s.ink = max(s.ink, ink_line(nail, 0.010, px) * 0.9);
    return s;
}

fn s_shutter(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32) -> Surf {
    var s = s_sheet(uv.yx, px, 0.10, seed);
    s.grad = s.grad.yx;
    s.tone = s.tone * 1.12;
    // Dented near the middle, dirty towards the foot.
    let dent = fbm(uv * 1.5 + seed * 40.0);
    s.grad = s.grad + (vec2<f32>(dent, fbm(uv * 1.5 + seed * 40.0 + 7.0)) - 0.5) * 0.7;
    s.tone = s.tone * mix(0.55, 1.0, smoothstep(-1.0, -0.4, uv.y / max(half.y, 0.01)));
    return s;
}

// Whole street front of a block: bays of 2.9 m, storeys of 2.8 m. scenery/city.rs uses the
// same grid for balconies and air conditioners.
fn s_facade(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32, far: bool, shops: bool) -> Surf {
    let n = max(vec2<f32>(1.0), round(half * 2.0 / vec2<f32>(2.9, 2.8)));
    let cs = half * 2.0 / n;
    let p = (uv + half) / cs;
    let id = floor(p);
    let f = (fract(p) - 0.5) * cs;
    let h = hash21(id + floor(seed * 971.0));
    let h2 = hash21(id * 1.7 + floor(seed * 577.0) + 40.0);
    let wuv = uv + seed * 60.0;
    var s: Surf;
    if (far) {
        s.tone = 0.9 + 0.3 * h;
        s.gloss = 0.05;
    } else {
        s = concrete_skin(wuv, px);
        let e = cs * 0.5 - abs(f);
        if (seed < 0.46) {
            // Prefab panels, one per bay, with crumbling sealant.
            s.tone = s.tone * (0.86 + 0.26 * h2);
            s.ink = max(s.ink, ink_line(min(e.x, e.y), 0.014 + 0.012 * vnoise(wuv * 3.0), px) * 0.95);
        } else if (seed < 0.68) {
            // Brick infill between concrete floors.
            if (e.y > 0.15) {
                s = s_masonry(wuv, px, 0.25, 0.082, 0.5);
                s.tone = s.tone * 0.80;
            } else {
                s.ink = max(s.ink, ink_line(abs(e.y - 0.15), 0.008, px));
            }
        } else {
            // Painted render, flaking off.
            let flake = smoothstep(0.600, 0.620, fbm(wuv * 0.8 + 13.0) + (vnoise(wuv * 9.0) - 0.5) * 0.06);
            s.tone = mix(s.tone * 1.16, s.tone * 0.86, flake);
            s.ink = max(s.ink, flake * (1.0 - flake) * 2.0 * clamp(1.0 - px * 14.0, 0.0, 1.0));
            s.ink = max(s.ink, ink_line(e.y, 0.010, px) * 0.7);
        }
    }
    if (shops && id.y < 0.5) {
        // Street level belongs to the doors and shutters set in front of it.
        s.tone = s.tone * 0.86;
        s.ink = max(s.ink, ink_line(cs.y * 0.5 - f.y, 0.030, px));
        return s;
    }
    // The window: a hole with depth, a sill and a frame.
    let wide = h2 > 0.70;
    let wh = vec2<f32>(select(0.62, 1.02, wide), 0.68);
    let w = f - vec2<f32>(0.0, 0.14);
    let d = rect_d(w, wh);
    // Dirty water runs off the sill.
    let below = -w.y - wh.y;
    if (below > 0.0 && abs(w.x) < wh.x + 0.05) {
        s.tone = s.tone * (1.0 - 0.45 * smoothstep(0.45, 0.8, vnoise(vec2<f32>(wuv.x * 12.0, 2.0))) * (1.0 - smoothstep(0.0, 1.2, below)));
    }
    if (d < 0.07 && d > 0.0) {
        s.tone = select(1.15, 1.45, below > -0.02);
        s.ink = 0.0;
    }
    s.ink = max(s.ink, ink_line(abs(d - 0.07), 0.007, px) * 0.8);
    if (d <= 0.0) {
        s.ink = 0.0;
        s.grad = vec2<f32>(0.0);
        s.tone = 0.10 + 0.10 * h2;
        s.gloss = select(0.90, 0.2, far);
        let mull = min(abs(abs(w.x) - select(0.0, 0.36, wide)), abs(w.y - 0.30));
        if (h < 0.15) {
            // Boarded over.
            let b = s_planks(vec2<f32>(w.y + (h2 - 0.5) * w.x * 0.2, w.x), vec2<f32>(9.0), false, px, h);
            s.tone = b.tone * 0.95;
            s.ink = b.ink;
            s.gloss = 0.08;
        } else if (h < 0.24) {
            // Steel plate, welded shut.
            s.tone = 0.55 + 0.3 * vnoise(wuv * 4.0);
            s.ink = max(ink_line(abs(d + 0.05), 0.012, px), ink_line(abs(w.x - w.y * 0.9), 0.02, px) * 0.6);
            s.gloss = 0.35;
        } else {
            // Somebody still lives behind a few of them.
            if (h > select(0.945, 0.93, far)) {
                s.glow = 0.55 + 0.45 * h2;
                s.gloss = 0.2;
            } else if (h2 < 0.35 && w.y > wh.y - 0.95 * h) {
                s.tone = 0.42;
                s.gloss = 0.3;
            }
            if (h > 0.36 && h < 0.60) {
                // Welded grille.
                let g = min(abs(fract(w.x / 0.16) - 0.5) * 0.16, abs(fract(w.y / 0.34) - 0.5) * 0.34);
                s.ink = max(s.ink, ink_line(g, 0.010, px) * 0.9);
                s.glow = s.glow * 0.7;
            }
        }
        s.ink = max(s.ink, ink_line(mull, 0.022, px) * 0.85);
        // Shadow of the reveal along the top and one side.
        let rev = max(1.0 - smoothstep(0.0, 0.17, wh.y - w.y), 1.0 - smoothstep(0.0, 0.12, w.x + wh.x));
        s.ink = max(s.ink, rev * 0.85);
        s.glow = s.glow * (1.0 - rev * 0.6);
    }
    return s;
}

// Offices: strips of glass between concrete bands, many panes blown out.
fn s_office(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32) -> Surf {
    let n = max(vec2<f32>(1.0), round(half * 2.0 / vec2<f32>(1.45, 3.3)));
    let cs = half * 2.0 / n;
    let p = (uv + half) / cs;
    let id = floor(p);
    let f = (fract(p) - 0.5) * cs;
    let h = hash21(id + floor(seed * 971.0));
    var s = concrete_skin(uv + seed * 60.0, px);
    s.tone = s.tone * 0.95;
    let band = abs(f.y - 0.15) - 0.98;
    s.ink = max(s.ink, ink_line(abs(band), 0.012, px) * 0.8);
    if (band < 0.0) {
        let e = cs.x * 0.5 - abs(f.x);
        s.ink = 0.0;
        s.grad = (hash22(id + 4.0) - 0.5) * 0.10;
        s.tone = 0.13 + 0.14 * h;
        s.gloss = 0.95;
        if (h < 0.34) {
            // Empty frame, sometimes with teeth of glass left.
            let teeth = 0.30 * vnoise(vec2<f32>(f.x * 7.0 + h * 70.0, id.y)) - (f.y + 0.83);
            let hole = 1.0 - step(0.0, teeth) * step(0.17, h);
            s.tone = mix(0.30, 0.03, hole);
            s.gloss = mix(0.9, 0.0, hole);
        } else if (h < 0.42) {
            s = s_planks(vec2<f32>(f.y, f.x), vec2<f32>(9.0), false, px, h);
        } else if (h > 0.975) {
            s.glow = 0.7;
            s.gloss = 0.2;
        }
        s.ink = max(s.ink, ink_line(e, 0.030, px) * 0.9);
        s.ink = max(s.ink, (1.0 - smoothstep(0.0, 0.16, -band)) * step(0.15, f.y) * 0.8);
    }
    return s;
}

fn s_tile(uv: vec2<f32>, px: f32) -> Surf {
    let sz = 0.15;
    let id = floor(uv / sz);
    let f = (fract(uv / sz) - 0.5) * sz;
    let hb = hash21(id);
    let gone = step(0.62, fbm(uv * 0.9 + 3.0) + 0.10 * (hb - 0.5));
    var s: Surf;
    s.tone = mix(1.25 + 0.16 * hb, 0.60, gone) * (0.8 + 0.4 * vnoise(uv * 1.3));
    s.ink = ink_line(sz * 0.5 - max(abs(f.x), abs(f.y)), 0.004, px) * 0.8;
    s.grad = (hash22(id) - 0.5) * 0.12;
    s.gloss = mix(0.75, 0.1, gone);
    return s;
}

fn s_grass(uv: vec2<f32>, px: f32) -> Surf {
    let near = clamp(1.0 - px * 16.0, 0.0, 1.0);
    let tuft = vnoise(uv * vec2<f32>(19.0, 13.0));
    let blade = vnoise(vec2<f32>(uv.x * 70.0 + tuft * 1.5, uv.y * 24.0));
    let bare = smoothstep(0.50, 0.64, fbm(uv * 0.35 + 5.0));
    var s: Surf;
    s.tone = mix(0.56 + (tuft - 0.5) * 0.5 + (blade - 0.5) * 0.5 * near, 0.74 + 0.2 * tuft, bare);
    s.ink = smoothstep(0.70, 0.86, blade) * near * 0.65 * (1.0 - bare);
    s.grad = (vec2<f32>(tuft, vnoise(uv * 16.0 + 9.0)) - 0.5) * 0.8;
    s.gloss = 0.08;
    return s;
}

// Railway: sleepers and two rails along the long side of the bed.
fn s_ballast(uv: vec2<f32>, dims: vec3<f32>, local: vec3<f32>, px: f32) -> Surf {
    let near = clamp(1.0 - px * 12.0, 0.0, 1.0);
    let st = vnoise(uv * 24.0);
    var s: Surf;
    s.tone = 0.70 + (st - 0.5) * 0.7 * near;
    s.ink = smoothstep(0.68, 0.82, 1.0 - st) * 0.8 * near;
    s.grad = (vec2<f32>(st, vnoise(uv * 24.0 + 9.0)) - 0.5) * 1.1 * near;
    s.gloss = 0.12;
    var across = local.x;
    var along = local.z;
    var wide = dims.x;
    if (dims.x > dims.z) {
        across = local.z;
        along = local.x;
        wide = dims.z;
    }
    let tracks = max(1.0, floor(wide * 2.0 / 4.5));
    let w = wide * 2.0 / tracks;
    let c = (fract((across + wide) / w) - 0.5) * w;
    let sl = rect_d(vec2<f32>(c, (fract(along / 0.62) - 0.5) * 0.62), vec2<f32>(1.25, 0.12));
    if (sl < 0.0) {
        s.tone = 0.62 + 0.2 * vnoise(vec2<f32>(c * 3.0, along * 40.0));
        s.grad = vec2<f32>(0.0);
        s.ink = 0.0;
    }
    s.ink = max(s.ink, ink_line(abs(sl), 0.012, px) * 0.9);
    let rail = abs(abs(c) - 0.76);
    if (rail < 0.045) {
        s.tone = 1.5;
        s.gloss = 0.7;
        s.ink = 0.0;
    }
    s.ink = max(s.ink, ink_line(abs(rail - 0.055), 0.014, px) * 0.9);
    return s;
}

// The city wall: storeys of cast concrete, stained by fifty years of rain.
fn s_bulwark(uv: vec2<f32>, px: f32) -> Surf {
    var s = concrete_skin(uv * 0.25, px * 0.25);
    let cs = vec2<f32>(6.0, 4.2);
    let id = floor(uv / cs);
    let f = fract(uv / cs) * cs;
    let e = min(min(f.x, cs.x - f.x), min(f.y, cs.y - f.y));
    s.tone = s.tone * (0.80 + 0.34 * hash21(id)) * 1.1;
    s.ink = max(s.ink, ink_line(e, 0.07, px) * 0.8);
    let run = vnoise(vec2<f32>(uv.x * 1.3, id.y * 3.0)) * 0.6 + vnoise(vec2<f32>(uv.x * 0.31, uv.y * 0.04)) * 0.6;
    s.tone = s.tone * (1.0 - 0.55 * smoothstep(0.50, 0.85, run));
    s.gloss = 0.05;
    return s;
}

fn s_steeldoor(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32) -> Surf {
    var s = s_metal(uv + seed * 9.0, px);
    s.tone = s.tone * 0.92;
    let e = half - abs(uv);
    let d = min(e.x, e.y);
    s.ink = max(s.ink, ink_line(abs(d - 0.09), 0.007, px) * 0.9);
    let rivet = length(vec2<f32>(abs(fract(uv.y / 0.22) - 0.5) * 0.22, e.x - 0.045));
    s.ink = max(s.ink, ink_line(rivet, 0.012, px) * 0.8);
    // Viewing slot.
    let slot = rect_d(uv - vec2<f32>(0.0, half.y * 0.52), vec2<f32>(0.16, 0.035));
    s.ink = max(s.ink, 1.0 - smoothstep(-0.004, 0.004, slot));
    return s;
}

fn s_girder(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32) -> Surf {
    // An I-beam: bright flanges, web in their shadow, stiffeners every metre.
    var s = s_metal(uv + seed * 9.0, px);
    let k = abs(uv.x) / max(half.x, 0.01);
    let web = 1.0 - smoothstep(0.70, 0.74, k);
    s.tone = s.tone * mix(1.25, 0.50, web);
    s.ink = max(s.ink, ink_line(abs(k - 0.72) * half.x, 0.007, px));
    let rib = abs(fract(uv.y / 0.9) - 0.5) * 0.9;
    s.tone = select(s.tone, s.tone * 1.9, web > 0.5 && rib < 0.022);
    return s;
}

fn s_carpaint(uv: vec2<f32>, half: vec2<f32>, px: f32, seed: f32) -> Surf {
    let rust = fbm(uv * 2.2 + seed * 30.0);
    let bare = smoothstep(0.60, 0.64, rust + (vnoise(uv * 19.0) - 0.5) * 0.08);
    var s = s_metal(uv + seed * 5.0, px);
    let dent = vec2<f32>(fbm(uv * 1.7), fbm(uv * 1.7 + 9.0)) - 0.5;
    s.tone = mix(1.05, s.tone * 0.80, bare);
    s.ink = max(s.ink * bare, bare * (1.0 - bare) * 1.6);
    s.gloss = mix(0.72, 0.15, bare);
    s.grad = s.grad * bare + dent * 0.55;
    s.tone = s.tone * mix(0.45, 1.0, smoothstep(-1.0, -0.3, uv.y / max(half.y, 0.01)));
    return s;
}

fn s_drum(uv: vec2<f32>, half: vec2<f32>, px: f32, up: f32) -> Surf {
    var s = s_metal(uv, px);
    if (up < 0.5) {
        let r = min(abs(abs(uv.y) - half.y * 0.33), abs(abs(uv.y) - half.y * 0.96));
        s.grad.y = s.grad.y + sign(uv.y) * (1.0 - smoothstep(0.0, 0.03, r)) * 0.7;
        s.ink = max(s.ink, ink_line(abs(r - 0.022), 0.006, px) * 0.9);
    }
    return s;
}

// ---- Pictograms. p is about -1..1, y up; the result is 0..1 cover.

fn stroke(d: f32, w: f32) -> f32 {
    return 1.0 - smoothstep(w - 0.02, w + 0.02, d);
}

fn digit(p: vec2<f32>, n: i32) -> f32 {
    // Seven stencil bars: top, upper right, lower right, bottom, lower left, upper left, middle.
    var codes = array<i32, 10>(63, 6, 91, 79, 102, 109, 125, 7, 127, 111);
    let c = codes[n % 10];
    let x = 0.26;
    var d = 9.0;
    if ((c & 1) != 0) { d = min(d, seg_d(p, vec2<f32>(-x + 0.08, 0.6), vec2<f32>(x - 0.08, 0.6))); }
    if ((c & 2) != 0) { d = min(d, seg_d(p, vec2<f32>(x, 0.5), vec2<f32>(x, 0.1))); }
    if ((c & 4) != 0) { d = min(d, seg_d(p, vec2<f32>(x, -0.1), vec2<f32>(x, -0.5))); }
    if ((c & 8) != 0) { d = min(d, seg_d(p, vec2<f32>(-x + 0.08, -0.6), vec2<f32>(x - 0.08, -0.6))); }
    if ((c & 16) != 0) { d = min(d, seg_d(p, vec2<f32>(-x, -0.1), vec2<f32>(-x, -0.5))); }
    if ((c & 32) != 0) { d = min(d, seg_d(p, vec2<f32>(-x, 0.5), vec2<f32>(-x, 0.1))); }
    if ((c & 64) != 0) { d = min(d, seg_d(p, vec2<f32>(-x + 0.08, 0.0), vec2<f32>(x - 0.08, 0.0))); }
    return stroke(d, 0.085);
}

fn arrow(p: vec2<f32>) -> f32 {
    let head = max(p.y - 0.80, abs(p.x) + p.y - 0.80);
    let tip = max(head, -(p.y - 0.10));
    let stem = rect_d(p - vec2<f32>(0.0, -0.30), vec2<f32>(0.20, 0.45));
    return 1.0 - smoothstep(-0.02, 0.02, min(tip, stem));
}

fn person(p: vec2<f32>) -> f32 {
    var d = length(p - vec2<f32>(0.0, 0.50)) - 0.16;
    d = min(d, seg_d(p, vec2<f32>(0.0, 0.22), vec2<f32>(0.0, -0.18)) - 0.12);
    d = min(d, seg_d(p, vec2<f32>(0.05, 0.22), vec2<f32>(0.32, -0.08)) - 0.055);
    d = min(d, seg_d(p, vec2<f32>(-0.05, 0.22), vec2<f32>(-0.30, 0.02)) - 0.055);
    d = min(d, seg_d(p, vec2<f32>(0.03, -0.20), vec2<f32>(0.24, -0.70)) - 0.07);
    d = min(d, seg_d(p, vec2<f32>(-0.03, -0.20), vec2<f32>(-0.22, -0.70)) - 0.07);
    return 1.0 - smoothstep(-0.02, 0.02, d);
}

// Numbers must match `Glyph` in scenery/city.rs.
fn glyph(which: i32, p: vec2<f32>, uv: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    switch (which) {
        case 0: { return arrow(vec2<f32>(p.y, p.x)); }
        case 1: { return arrow(p); }
        case 2: {
            // Shelter: a roof over a running figure.
            let roof = min(seg_d(p, vec2<f32>(-0.85, 0.30), vec2<f32>(0.0, 0.88)), seg_d(p, vec2<f32>(0.85, 0.30), vec2<f32>(0.0, 0.88)));
            return max(stroke(roof, 0.09), person((p - vec2<f32>(0.0, -0.22)) * 1.35));
        }
        case 3: {
            // Danger: a triangle with three claw strokes.
            let t = min(seg_d(p, vec2<f32>(-0.88, -0.72), vec2<f32>(0.0, 0.85)), seg_d(p, vec2<f32>(0.88, -0.72), vec2<f32>(0.0, 0.85)));
            let b = min(t, seg_d(p, vec2<f32>(-0.88, -0.72), vec2<f32>(0.88, -0.72)));
            var c = 9.0;
            for (var i = -1; i <= 1; i = i + 1) {
                let x = f32(i) * 0.24;
                c = min(c, seg_d(p, vec2<f32>(x + 0.09, 0.16 - abs(x)), vec2<f32>(x - 0.09, -0.48)) * 1.5);
            }
            return max(stroke(b, 0.09), stroke(c, 0.08));
        }
        case 4: {
            // Three deep gouges, ragged and tapering.
            var c = 0.0;
            for (var i = -1; i <= 1; i = i + 1) {
                let x = f32(i) * half.x * 0.52;
                let k = uv.y / max(half.y, 0.01);
                let mid = x + k * half.x * 0.32 + (vnoise(vec2<f32>(uv.y * 5.0, f32(i) * 7.0 + r * 40.0)) - 0.5) * 0.09;
                let wide = 0.050 * (1.0 - k * k) * (0.7 + 0.6 * vnoise(uv * 14.0 + f32(i)));
                c = max(c, 1.0 - smoothstep(wide - 0.006, wide, abs(uv.x - mid)));
            }
            return c;
        }
        case 5: {
            // Chalk tally: groups of four crossed out.
            let g = (p.x + 1.4) / 0.7;
            let q = vec2<f32>(fract(g) * 0.7 - 0.35, p.y);
            var d = 9.0;
            for (var i = 0; i < 4; i = i + 1) {
                let x = -0.21 + f32(i) * 0.13;
                d = min(d, seg_d(q, vec2<f32>(x, -0.55), vec2<f32>(x + 0.03, 0.55)));
            }
            d = min(d, seg_d(q, vec2<f32>(-0.30, -0.30), vec2<f32>(0.28, 0.32)));
            return stroke(d, 0.028) * step(abs(p.x), 1.4) * step(0.35, vnoise(uv * 60.0));
        }
        case 6: { return 1.0; }
        case 7: {
            let d = length(uv) / half.x;
            let ring = stroke(abs(d - 0.92), 0.05);
            let grid = step(0.35, abs(fract(uv.x / 0.10) - 0.5)) + step(0.35, abs(fract(uv.y / 0.10) - 0.5));
            return select(0.0, 0.35 + 0.65 * clamp(ring + grid * step(d, 0.84), 0.0, 1.0), d < 0.98);
        }
        case 8: {
            // Bus.
            var c = 1.0 - smoothstep(-0.02, 0.02, rect_d(p, vec2<f32>(0.72, 0.48)) - 0.08);
            c = c * smoothstep(-0.02, 0.02, rect_d(vec2<f32>(abs(p.x) - 0.36, p.y - 0.16), vec2<f32>(0.26, 0.17)));
            return max(c, stroke(length(vec2<f32>(abs(p.x) - 0.42, p.y + 0.62)), 0.17));
        }
        case 9: { return 1.0 - smoothstep(-0.02, 0.02, min(rect_d(p, vec2<f32>(0.72, 0.24)), rect_d(p, vec2<f32>(0.24, 0.72)))); }
        case 10: {
            let k = i32(r * 97.0);
            return max(digit(p + vec2<f32>(0.42, 0.0), k / 10), digit(p - vec2<f32>(0.42, 0.0), k % 10));
        }
        case 11: { return step(0.5, fract((uv.x + uv.y) / 0.42)); }
        case 12: {
            // A cup with a handle, a saucer and two curls of steam.
            let body = rect_d(p - vec2<f32>(-0.08, -0.14), vec2<f32>(0.42 - 0.12 * clamp(-0.14 - p.y, 0.0, 0.4), 0.30));
            var c = 1.0 - smoothstep(-0.01, 0.02, body - 0.03);
            c = max(c, stroke(length(p - vec2<f32>(0.42, -0.10)) - 0.17, 0.05));
            c = max(c, 1.0 - smoothstep(-0.01, 0.02, rect_d(p - vec2<f32>(-0.05, -0.60), vec2<f32>(0.68, 0.045))));
            for (var i = 0; i < 2; i = i + 1) {
                let x = -0.24 + 0.30 * f32(i) + 0.07 * sin(p.y * 9.0 + f32(i));
                c = max(c, stroke(abs(p.x - x), 0.045) * step(0.30, p.y) * step(p.y, 0.80));
            }
            return c;
        }
        case 13: {
            // Lines of handwriting nobody can read, with prices at the end.
            let row = floor((half.y - uv.y - 0.06) / 0.105);
            let y = fract((half.y - uv.y - 0.06) / 0.105) - 0.5;
            if (uv.y > half.y - 0.06 || uv.y < -half.y + 0.07) {
                return 0.0;
            }
            let x = (uv.x + half.x) / (2.0 * half.x);
            let end = 0.42 + 0.26 * hash21(vec2<f32>(row, r * 30.0));
            let word = step(0.16, vnoise(vec2<f32>(uv.x * 11.0, row * 7.0 + r * 9.0)));
            let wave = (vnoise(vec2<f32>(uv.x * 62.0, row * 3.0)) - 0.5) * 0.75;
            let big = select(1.0, 1.7, row < 0.5);
            let text = stroke(abs(y * 0.105 - wave * 0.045 * big), 0.0065 * big) * word;
            let on = (step(0.08, x) * step(x, end)) + (step(0.80, x) * step(x, 0.92)) * step(0.5, row);
            return text * clamp(on, 0.0, 1.0);
        }
        case 14: {
            // Siren drill: the figure runs to the roof, three lines tell when.
            let q = (p - vec2<f32>(0.0, 0.28)) * 1.55;
            let roof = min(seg_d(q, vec2<f32>(-0.85, 0.30), vec2<f32>(0.0, 0.88)), seg_d(q, vec2<f32>(0.85, 0.30), vec2<f32>(0.0, 0.88)));
            var c = max(stroke(roof, 0.09), person((q - vec2<f32>(0.0, -0.22)) * 1.35));
            for (var i = 0; i < 3; i = i + 1) {
                let y = -0.62 - 0.19 * f32(i);
                let l = 0.70 - 0.16 * f32(i);
                c = max(c, 1.0 - smoothstep(-0.01, 0.02, rect_d(p - vec2<f32>(l - 0.70, y), vec2<f32>(l, 0.045))));
            }
            return c;
        }
        case 15: {
            let e = min(half.x - abs(uv.x), half.y - abs(uv.y));
            let edge = 1.0 - smoothstep(0.014, 0.018, e);
            if (r > 0.69) {
                // A child's drawing: three people hand in hand, a house, a sun. Nobody has a face.
                let q = vec2<f32>(p.x + 0.35, p.y + 0.25);
                var d = 9.0;
                for (var i = 0; i < 3; i = i + 1) {
                    let k = select(1.0, 0.62, i == 1);
                    let o = (q - vec2<f32>(-0.55 + 0.52 * f32(i), (k - 1.0) * 0.45)) / k;
                    var m = abs(length(o - vec2<f32>(0.0, 0.42)) - 0.15);
                    m = min(m, seg_d(o, vec2<f32>(0.0, 0.26), vec2<f32>(0.0, -0.15)));
                    m = min(m, seg_d(o, vec2<f32>(0.0, -0.15), vec2<f32>(0.16, -0.50)));
                    m = min(m, seg_d(o, vec2<f32>(0.0, -0.15), vec2<f32>(-0.16, -0.50)));
                    m = min(m, seg_d(o, vec2<f32>(-0.30, 0.02), vec2<f32>(0.30, 0.02)));
                    d = min(d, m * k);
                }
                let h = p - vec2<f32>(0.90, -0.22);
                d = min(d, abs(rect_d(h, vec2<f32>(0.26, 0.24))));
                d = min(d, seg_d(h, vec2<f32>(-0.34, 0.24), vec2<f32>(0.0, 0.56)));
                d = min(d, seg_d(h, vec2<f32>(0.34, 0.24), vec2<f32>(0.0, 0.56)));
                d = min(d, abs(length(p - vec2<f32>(-0.95 + 0.5 * r, 0.66)) - 0.14));
                return max(1.0 - smoothstep(0.025, 0.045, d + 0.02 * (vnoise(p * 9.0) - 0.5)), 0.0) * 0.8;
            }
            if (r > 0.35) {
                // Head and shoulders, drawn as one dark shape.
                let lean = 0.10 * sin(r * 60.0);
                let o = p - vec2<f32>(lean, -0.10);
                let head = length((o - vec2<f32>(0.0, 0.30)) * vec2<f32>(1.18, 1.0)) - 0.27;
                let hair = length((o - vec2<f32>(0.0, 0.40 + 0.06 * sin(r * 90.0))) * vec2<f32>(1.05, 1.0)) - 0.27;
                let body = max(length((o - vec2<f32>(0.0, -1.02)) * vec2<f32>(0.95, 0.80)) - 0.78, -1.0);
                var c = 0.30 * (1.0 - smoothstep(-0.01, 0.02, head));
                c = max(c, 0.92 * (1.0 - smoothstep(-0.01, 0.02, max(hair, -(head + 0.08 + 0.10 * (0.55 - o.y))))));
                c = max(c, 0.74 * (1.0 - smoothstep(-0.01, 0.02, body)));
                return max(c * step(0.03, e), edge);
            }
            // Framed drawing: hills, a sun, somewhere with no Wall.
            let hill = 0.16 * sin(p.x * 2.3 + r * 20.0) + 0.09 * sin(p.x * 5.1 + r * 9.0) - 0.15;
            var c = 0.75 * step(p.y, hill) * step(0.4, fract((p.x + p.y * 0.6) * 7.0));
            c = max(c, stroke(abs(p.y - hill), 0.03));
            c = max(c, stroke(abs(length(p - vec2<f32>(0.35 - 2.0 * r, 0.42)) - 0.14), 0.03));
            return max(c * step(0.03, e), edge);
        }
        default: { return 0.0; }
    }
}

fn tiles(uv: vec2<f32>, size: f32, px: f32) -> Surf {
    let c = floor(uv / size);
    let e = size * 0.5 - max(abs(fract(uv.x / size) - 0.5), abs(fract(uv.y / size) - 0.5)) * size;
    let h = hash22(c + 3.0);
    var s: Surf;
    s.tone = 1.0 + (h.x - 0.5) * 0.16;
    s.ink = ink_line(e, 0.0035, px) * 0.65;
    s.grad = (h - 0.5) * 0.07;
    s.gloss = 0.55;
    return s;
}

// Inner walls. What they are made of says who uses the room.
fn s_roomwall(uv: vec2<f32>, px: f32, up: f32) -> Surf {
    var s: Surf;
    if (room_id < 0) {
        return s_plaster(uv, px);
    }
    let near = clamp(1.0 - px * 24.0, 0.0, 1.0);
    let cloud = fbm(uv * 0.8 + 21.0);
    let grain = vnoise(uv * 26.0);
    // Smooth old paint as the ground of everything.
    s.tone = 1.16 + (cloud - 0.5) * 0.20 + (grain - 0.5) * 0.07 * near;
    s.grad = (vec2<f32>(grain, vnoise(uv * 26.0 + 9.0)) - 0.5) * 0.10 * near;
    s.gloss = 0.07;
    s.ink = 0.0;
    let crack = abs(vnoise(uv * 0.85 + (vnoise(uv * 6.0) - 0.5) * 0.22 + 60.0) - 0.5);
    let cracks = ink_line(crack, 0.0028, px * 0.9) * smoothstep(0.52, 0.64, cloud) * 0.8;
    let y = room_y;
    let wall = i32(room_kind.z + 0.5);
    let owner = i32(room_kind.y + 0.5);
    if (up > 0.5) {
        // Ceiling: one brown ring where the neighbours' bath ran over.
        let q = uv * 0.33;
        let c = floor(q);
        let at = hash22(c + 7.0);
        let d = length(fract(q) - 0.3 - 0.4 * at) + (vnoise(uv * 3.0) - 0.5) * 0.10;
        let has = step(0.72, hash21(c + 1.0));
        s.tone = s.tone * (1.0 - 0.22 * has * smoothstep(0.03, 0.0, abs(d - 0.17)) - 0.07 * has * step(d, 0.17));
        s.ink = cracks * 0.7;
        return s;
    }
    if (wall == 1) {
        // White tiles to the shoulder, oil paint above.
        if (y < 1.52) {
            s = tiles(vec2<f32>(uv.x, y), 0.152, px);
            s.tone = s.tone * 1.34;
            let c = floor(vec2<f32>(uv.x, y) / 0.152);
            let lost = step(0.985, hash21(c + 40.0));
            s.tone = mix(s.tone, 0.66 + 0.2 * grain, lost);
            s.gloss = mix(s.gloss, 0.05, lost);
            s.tone = s.tone * mix(1.0, 0.42, step(1.368, y));
            s.tone = s.tone * (1.0 - 0.20 * smoothstep(0.35, 0.0, y));
        } else {
            s.tone = s.tone * 0.86;
            s.ink = max(cracks * 0.6, ink_line(abs(y - 1.52), 0.006, px));
        }
    } else if (wall == 2) {
        // Wallpaper, every home its own, with worn and faded places.
        var pattern = 0.0;
        var ground = 0.98;
        if (owner == 0) {
            let size = vec2<f32>(0.17, 0.21);
            let row = floor(uv.y / size.y);
            let q = (fract(vec2<f32>(uv.x / size.x + 0.5 * (row - 2.0 * floor(row * 0.5)), uv.y / size.y)) - 0.5) * size;
            let a = atan2(q.y, q.x);
            pattern = 1.0 - smoothstep(0.0, 0.006 + px, length(q) - 0.026 * (0.72 + 0.28 * cos(a * 5.0)));
            pattern = max(pattern, 1.0 - smoothstep(0.0, 0.004 + px, seg_d(q, vec2<f32>(0.0, -0.03), vec2<f32>(0.022, -0.085)) - 0.0025));
            pattern = pattern * 0.34;
        } else if (owner == 1) {
            pattern = smoothstep(0.5 - 0.02, 0.5 + 0.02, abs(fract(uv.x / 0.22) - 0.5) * 2.0) * 0.13;
            ground = 1.12;
        } else if (owner == 2) {
            ground = 0.84;
            pattern = ink_line(abs(fract(uv.x / 0.58) - 0.5) * 0.58, 0.003, px) * 0.35;
        } else if (owner == 3) {
            let q = abs(fract(vec2<f32>(uv.x / 0.24 + uv.y / 0.34, uv.x / 0.24 - uv.y / 0.34)) - 0.5);
            pattern = (1.0 - smoothstep(0.02, 0.05, min(q.x, q.y))) * 0.26;
            pattern = max(pattern, step(max(q.x, q.y), 0.13) * 0.20);
        } else {
            let k = abs(fract(uv.x / 0.15) - 0.5) * 2.0;
            pattern = max(step(0.90, k), step(abs(k - 0.72), 0.03)) * 0.28;
        }
        s.tone = s.tone * ground * (1.0 - pattern * near);
        // Seams, and one strip that has come loose.
        s.ink = ink_line(abs(fract(uv.x / 0.53) - 0.5) * 0.53, 0.0018, px) * 0.35;
        s.ink = max(s.ink, cracks * 0.5);
    } else if (wall == 3) {
        // Oil paint to the chest, chipped by a hundred bicycles.
        let chip = smoothstep(0.60, 0.63, fbm(uv * 2.6 + 4.0) + 0.10 * smoothstep(0.5, 0.1, abs(y - 0.75)));
        if (y < 1.38) {
            s.tone = mix(s.tone * 0.56, 1.10, chip);
            s.gloss = mix(0.34, 0.05, chip);
            s.ink = chip * (1.0 - chip) * 2.6;
        } else {
            s.tone = s.tone * 0.92;
            s.ink = cracks;
        }
        s.tone = s.tone * mix(1.0, 0.30, step(abs(y - 1.38), 0.014));
    } else if (wall == 4) {
        s.tone = 1.05;
        s.gloss = 0.5;
        s.ink = ink_line(abs(fract(uv.x / 0.7) - 0.5) * 0.7, 0.003, px) * 0.6;
    } else if (wall == 5) {
        // Brick under a thin whitewash.
        s = s_masonry(uv, px, 0.25, 0.075, 0.7);
        let wash = smoothstep(0.35, 0.60, cloud);
        s.tone = mix(s.tone * 0.80, 1.06, 0.45 + 0.45 * wash);
        s.ink = s.ink * (0.75 - 0.35 * wash);
    } else {
        s.ink = cracks;
    }
    // Hands along the wall and mops along the floor have left their lines.
    s.tone = s.tone * (1.0 - 0.10 * smoothstep(0.25, 0.0, abs(y - 1.05)) * cloud * 1.4 - 0.16 * smoothstep(0.16, 0.0, y));
    return s;
}

fn s_roomfloor(uv: vec2<f32>, px: f32) -> Surf {
    let kind = i32(room_kind.w + 0.5);
    let worn = vnoise(uv * 1.1) * 0.6 + vnoise(uv * 8.0) * 0.4;
    var s: Surf;
    if (kind == 2) {
        // Parquet laid in fish bones.
        let w = 0.075;
        let n = 5.0;
        let q = vec2<f32>(uv.x + uv.y, uv.y - uv.x) * 0.70710678 / w;
        let cell = floor(q);
        let m = (cell.x + cell.y) - 2.0 * n * floor((cell.x + cell.y) / (2.0 * n));
        let flat_way = m < n;
        let along = select(q.y, q.x, flat_way);
        let cross = select(q.x, q.y, flat_way);
        let start = select(cell.y - (m - n), cell.x - m, flat_way);
        let id = vec2<f32>(start, floor(cross) + select(91.0, 0.0, flat_way));
        let hb = hash21(id);
        let a = along - start;
        let e = min(min(fract(cross), 1.0 - fract(cross)), min(a, n - a)) * w;
        let fibre = vnoise(vec2<f32>(along * w * 5.0 + hb * 9.0, cross * w * 90.0));
        let near = clamp(1.0 - px * 24.0, 0.0, 1.0);
        s.tone = 0.86 + 0.34 * hb + (fibre - 0.5) * 0.30 * near - 0.14 * worn;
        s.ink = ink_line(e, 0.0025, px) * 0.75;
        s.grad = vec2<f32>((hb - 0.5) * 0.05, 0.0);
        s.gloss = 0.34;
    } else if (kind == 1) {
        s = tiles(uv, 0.10, px);
        let c = floor(uv / 0.10);
        let dark = step(3.5, c.x - 4.0 * floor(c.x / 4.0) + 0.6) * step(3.5, c.y - 4.0 * floor(c.y / 4.0) + 0.6);
        s.tone = s.tone * mix(1.12, 0.38, dark) * (0.86 + 0.22 * worn);
    } else if (kind == 3) {
        // Ground stone chips in cement, rubbed smooth along the middle.
        let b = blocks(uv, 0.11, 0.11);
        let a = vnoise(uv * 47.0);
        let c = vnoise(uv * 31.0 + 9.0);
        let near = clamp(1.0 - px * 30.0, 0.0, 1.0);
        s.tone = 0.96 + (worn - 0.5) * 0.24;
        s.tone = s.tone * (1.0 - 0.45 * smoothstep(0.66, 0.70, a) * near + 0.30 * smoothstep(0.68, 0.72, c) * near);
        let crack = abs(vnoise(uv * 0.7 + (vnoise(uv * 5.0) - 0.5) * 0.25) - 0.5);
        s.ink = ink_line(crack, 0.003, px) * 0.7;
        s.gloss = 0.36;
    } else if (kind == 4) {
        let k = abs(fract(uv.y / 0.045) - 0.5) * 2.0;
        let near = clamp(1.0 - px * 40.0, 0.0, 1.0);
        s.tone = 0.52 + 0.20 * smoothstep(0.3, 0.6, k) * near - 0.10 * worn;
        s.grad = vec2<f32>(0.0, (k - 0.5) * 0.3 * near);
        s.gloss = 0.28;
    } else {
        // Black and white, softened by years of mopping.
        let size = 0.30;
        let c = floor(uv / size);
        let e = size * 0.5 - max(abs(fract(uv.x / size) - 0.5), abs(fract(uv.y / size) - 0.5)) * size;
        let black = abs(fract((c.x + c.y) * 0.5)) > 0.25;
        s.tone = select(1.34, 0.52, black) * (0.86 + 0.26 * worn) * (0.95 + 0.1 * hash21(c));
        s.ink = ink_line(e, 0.004, px) * 0.7;
        s.grad = (hash22(c) - 0.5) * 0.04;
        s.gloss = 0.46;
    }
    return s;
}

fn s_paneldoor(uv: vec2<f32>, half: vec2<f32>, unit: bool, px: f32, seed: f32, up: f32) -> Surf {
    var s = s_planks(vec2<f32>(uv.x * 0.25, uv.y), vec2<f32>(9.0), false, px, seed);
    s.tone = 0.92 + (s.tone - 0.8) * 0.35;
    s.ink = s.ink * 0.2;
    s.gloss = 0.26;
    if (up > 0.5 || half.x < 0.2) {
        return s;
    }
    let e = min(half.x - abs(uv.x), half.y - abs(uv.y));
    for (var i = 0; i < 2; i = i + 1) {
        let top = i == 0;
        let c = vec2<f32>(0.0, half.y * select(-0.50, 0.38, top));
        let d = rect_d(uv - c, vec2<f32>(half.x - 0.13, half.y * select(0.30, 0.44, top)));
        s.ink = max(s.ink, ink_line(abs(d), 0.005, px) * 0.9);
        s.ink = max(s.ink, ink_line(abs(d + 0.045), 0.004, px) * 0.6);
        if (d < 0.0) {
            s.tone = s.tone * select(1.06, 0.80, d > -0.045);
        }
    }
    s.ink = max(s.ink, ink_line(e, 0.007, px));
    // Painted over many times, rubbed bare around the handle; kicked at the foot.
    let hand = uv - vec2<f32>(half.x - 0.085, -half.y * 0.06);
    s.tone = s.tone * (1.0 - 0.30 * exp(-dot(hand, hand) * 60.0)) * (1.0 - 0.28 * smoothstep(0.30, 0.0, uv.y + half.y));
    let plate = rect_d(hand, vec2<f32>(0.022, 0.085));
    let lever = rect_d(hand - vec2<f32>(-0.045, 0.02), vec2<f32>(0.055, 0.010));
    if (min(plate, lever) < 0.0) {
        s.tone = 1.9;
        s.gloss = 0.6;
    }
    s.ink = max(s.ink, ink_line(abs(min(plate, lever)), 0.004, px) * 0.9);
    return s;
}

fn surface(kind: i32, uv: vec2<f32>, half: vec2<f32>, unit: bool, px: f32, seed: f32, up: f32) -> Surf {
    var s: Surf;
    s.tone = 1.0;
    s.grad = vec2<f32>(0.0);
    s.ink = 0.0;
    s.gloss = 0.05;
    switch (kind) {
        case 1: { s = s_cobble(uv, px); }
        case 2: { s = s_masonry(uv, px, 0.62, 0.31, 1.0); }
        case 3: { s = s_masonry(uv + 0.31, px, 0.94, 0.55, 0.45); s.tone = s.tone * 1.08; }
        case 4: { s = s_planks(uv, half, unit, px, seed); }
        case 5, 17, 51: { s = s_metal(uv + seed * 9.0, px); }
        case 6, 50: { s = s_cloth(uv + seed * 9.0, px, 1.0); }
        case 7: { s.tone = 0.6; s.gloss = 1.0; }
        case 8: { s = s_sandbag(uv, px); }
        case 10: { s = s_roof(uv, px); }
        case 11: {
            s = s_metal(uv * 0.6 + seed * 9.0, px);
            s.gloss = 0.62;
            s.grad = s.grad * 0.7;
        }
        case 12: { s = s_cloth(uv * 1.6 + seed * 9.0, px * 1.6, 0.45); }
        case 13: { s = s_window(uv, half, px); }
        case 14: {
            let g = vnoise(uv * 14.0 + seed * 33.0);
            s.tone = 0.65 + 0.5 * seed + (g - 0.5) * 0.5;
            s.grad = (vec2<f32>(g, vnoise(uv * 14.0 + seed * 33.0 + 9.0)) - 0.5) * 0.7;
            s.gloss = 0.15;
        }
        case 15: { s = s_plaster(uv, px); }
        case 16: { s = s_crate(uv, half, px, seed); }
        case 19: {
            s = s_planks(uv * vec2<f32>(1.0, 1.0), vec2<f32>(9.0), false, px, seed);
            let hoop = min(abs(abs(uv.y) - 0.20), abs(abs(uv.y) - 0.44));
            if (hoop < 0.035 && up < 0.5) {
                s = s_metal(uv, px);
                s.tone = s.tone * 0.55;
            }
            s.ink = max(s.ink, ink_line(abs(hoop - 0.035), 0.006, px));
        }
        case 20: { s = s_asphalt(uv, px); }
        case 21: { s = s_concrete(uv, px); }
        case 22: { s = s_paving(uv, px); }
        case 23: { s = s_corrugated(uv, px, seed); }
        case 24: { s = s_shutter(uv, half, px, seed); }
        case 25, 26: {
            if (up > 0.7) {
                s = concrete_skin(uv, px);
                s.tone = s.tone * 0.7;
            } else {
                s = s_facade(uv, half, px, seed, kind == 26, level_box);
            }
        }
        case 38: {
            if (up > 0.7) {
                s = concrete_skin(uv, px);
                s.tone = s.tone * 0.7;
            } else {
                s = s_office(uv, half, px, seed);
            }
        }
        case 39: {
            // Seen from above a station is a flat concrete roof.
            if (up > 0.7) {
                s = concrete_skin(uv, px);
                s.tone = s.tone * 0.7;
            } else {
                s = s_tile(uv, px);
            }
        }
        case 40: { s = s_grass(uv, px); }
        case 43: {
            // Furrows, with something thin growing in every other bed.
            s = s_grass(uv, px);
            let bed = floor(uv.x / 9.0);
            let across = select(uv.x, uv.y, abs(bed) % 2.0 < 0.5);
            let k = abs(fract(across / 0.8) - 0.5) * 2.0;
            let near = clamp(1.3 - px * 5.0, 0.0, 1.0);
            s.tone = mix(s.tone * 0.9, select(0.44, 0.80, k > 0.5) * (0.8 + 0.4 * vnoise(uv * 6.0)), near * 0.75);
            s.ink = max(s.ink * step(0.5, k), ink_line(abs(k - 0.5) * 0.4, 0.02, px) * near * 0.8);
        }
        case 42: {
            s.tone = 0.16;
            s.gloss = 1.0;
        }
        case 27: { s = s_bulwark(uv, px); }
        case 28: { s = s_steeldoor(uv, half, px, seed); }
        case 29: { s = s_shutter(uv, half, px, seed); s.tone = s.tone * 1.2; }
        case 30: { s = s_girder(uv, half, px, seed); }
        case 31: { s = s_drum(uv, half, px, up); }
        case 32: { s = s_carpaint(uv, half, px, seed); }
        case 33: { s.tone = 0.14 + 0.10 * vnoise(uv * 2.0 + seed * 9.0); s.gloss = 0.9; }
        case 34, 37: { s = s_metal(uv, px); }
        case 44: { s.gloss = 0.62; }
        case 47: { s = s_roomwall(uv, px, up); }
        case 48: { s = s_roomfloor(uv, px); }
        case 49: { s = s_paneldoor(uv, half, unit, px, seed, up); }
        case 45: {
            // Black and white tiles, a little worn where people walk.
            let c = floor(uv / 0.42);
            let e = 0.21 - max(abs(fract(uv.x / 0.42) - 0.5), abs(fract(uv.y / 0.42) - 0.5)) * 0.42;
            let black = abs(fract((c.x + c.y) * 0.5)) > 0.25;
            let worn = vnoise(uv * 1.1) * 0.5 + vnoise(uv * 9.0) * 0.5;
            s.tone = select(1.75, 0.34, black) * (0.86 + 0.28 * worn);
            s.ink = ink_line(e, 0.006, px) * 0.8;
            s.grad = (hash22(c) - 0.5) * 0.05;
            s.gloss = 0.48;
        }
        case 46: {
            // Frame, a tall pane, a kick plate and a handle.
            s = s_planks(uv.yx, half.yx, unit, px, seed);
            s.tone = s.tone * 0.75;
            let e = min(half.x - abs(uv.x), half.y - abs(uv.y));
            let pane = rect_d(uv - vec2<f32>(0.0, half.y * 0.16), vec2<f32>(half.x - 0.13, half.y * 0.70));
            if (pane < 0.0 && up < 0.5) {
                s.tone = 0.30;
                s.grad = vec2<f32>(0.0);
                s.ink = 0.0;
                s.gloss = 0.92;
            }
            s.ink = max(s.ink, ink_line(abs(pane), 0.010, px));
            s.ink = max(s.ink, ink_line(e, 0.008, px));
            let knob = rect_d(uv - vec2<f32>(half.x - 0.07, -half.y * 0.06), vec2<f32>(0.018, 0.10));
            if (knob < 0.0) {
                s.tone = 1.6;
                s.gloss = 0.6;
            }
        }
        default: {}
    }
    return s;
}

// Hand hatching whose spacing doubles with distance: even on screen, but fixed to the surface.
fn hatch(uv: vec2<f32>, px: f32, amount: f32) -> f32 {
    let level = log2(max(px * 7.0, 0.012));
    let l0 = floor(level);
    let wob = (vnoise(uv * 5.0) - 0.5) * 0.05;
    let a = uv.x * 0.78 + uv.y * 0.62 + wob;
    let b = uv.x * -0.55 + uv.y * 0.83 + wob;
    var ink = 0.0;
    for (var i = 0; i < 2; i = i + 1) {
        let sp = exp2(l0 + f32(i));
        let wt = select(1.0 - fract(level), fract(level), i == 1);
        let gap = vnoise(vec2<f32>(a / sp * 0.5, b / sp * 0.12) + 5.0);
        let l1 = abs(fract(a / sp) - 0.5) * 2.0;
        let l2 = abs(fract(b / sp + 0.3) - 0.5) * 2.0;
        let w1 = clamp(amount * 1.1 - 0.25, 0.0, 0.52) * smoothstep(0.15, 0.55, gap + amount * 0.3);
        let w2 = clamp(amount * 1.5 - 1.05, 0.0, 0.42);
        let k = max(1.0 - smoothstep(w1 - 0.18, w1 + 0.18, l1), (1.0 - smoothstep(w2 - 0.18, w2 + 0.18, l2)) * step(0.001, w2));
        ink = ink + k * wt * step(0.001, w1);
    }
    return ink;
}

fn moon_visibility(wp: vec3<f32>, n: vec3<f32>) -> f32 {
    if (frame.flags2.x < 0.5) {
        return 1.0;
    }
    let p = frame.moon_view_proj * vec4<f32>(wp + n * 0.045, 1.0);
    let uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    if (uv.x <= 0.002 || uv.x >= 0.998 || uv.y <= 0.002 || uv.y >= 0.998 || p.z >= 1.0) {
        return 1.0;
    }
    let t = 0.85 / 2048.0;
    let z = p.z - 0.0006;
    var v = textureSampleCompareLevel(moon_shadow, shadow_samp, uv + vec2<f32>(-t, -t), z);
    v = v + textureSampleCompareLevel(moon_shadow, shadow_samp, uv + vec2<f32>(t, -t), z);
    v = v + textureSampleCompareLevel(moon_shadow, shadow_samp, uv + vec2<f32>(-t, t), z);
    v = v + textureSampleCompareLevel(moon_shadow, shadow_samp, uv + vec2<f32>(t, t), z);
    return v * 0.25;
}

fn lamp_visibility(idx: u32, wp: vec3<f32>, n: vec3<f32>) -> f32 {
    if (frame.flags2.x < 0.5 || f32(idx) >= frame.flags2.z) {
        return 1.0;
    }
    let dist = length(wp - frame.lights[idx].pos_radius.xyz);
    let to = wp + n * (0.03 + dist * 0.012) - frame.lights[idx].pos_radius.xyz;
    let a = abs(to);
    var face = 0u;
    if (a.x >= a.y && a.x >= a.z) {
        face = select(1u, 0u, to.x > 0.0);
    } else if (a.y >= a.z) {
        face = select(3u, 2u, to.y > 0.0);
    } else {
        face = select(5u, 4u, to.z > 0.0);
    }
    let p = frame.cube_faces[idx * 6u + face] * vec4<f32>(to + frame.lights[idx].pos_radius.xyz, 1.0);
    if (p.w <= 0.0) {
        return 1.0;
    }
    let ndc = p.xyz / p.w;
    let tile = clamp(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5), vec2<f32>(0.004), vec2<f32>(0.996));
    let base = vec2<f32>((f32(face) + tile.x) / 6.0, (f32(idx) + tile.y) / 2.0);
    let t = vec2<f32>(0.8 / 3072.0, 0.8 / 1024.0);
    let z = ndc.z - 0.0008;
    var v = textureSampleCompareLevel(cube_shadow, shadow_samp, base + vec2<f32>(-t.x, -t.y), z);
    v = v + textureSampleCompareLevel(cube_shadow, shadow_samp, base + vec2<f32>(t.x, -t.y), z);
    v = v + textureSampleCompareLevel(cube_shadow, shadow_samp, base + vec2<f32>(-t.x, t.y), z);
    v = v + textureSampleCompareLevel(cube_shadow, shadow_samp, base + vec2<f32>(t.x, t.y), z);
    return v * 0.25;
}

// Three flat tones with narrow soft edges.
fn bands(x: f32) -> f32 {
    return 0.16 * smoothstep(0.02, 0.07, x) + 0.34 * smoothstep(0.22, 0.30, x) + 0.50 * smoothstep(0.55, 0.66, x);
}

fn gloss_spec(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, gloss: f32) -> f32 {
    let h = normalize(v + l);
    let e = mix(10.0, 220.0, gloss * gloss);
    let f = 0.25 + 0.75 * pow(1.0 - max(dot(v, h), 0.0), 4.0);
    return pow(max(dot(n, h), 0.0), e) * gloss * gloss * f * mix(0.8, 5.0, gloss);
}

@fragment
fn fs_main(in: VertexOut) -> FragmentOut {
    let kind = i32(in.mat_meta.y + 0.5);
    let seed = in.mat_meta.z;
    let unit = in.mat_meta.w > 0.5;
    let burning = in.mat_meta.w < -0.5;
    let modern = frame.moon_dir.w > 0.5;
    let day = select(0.0, day_at(in.world_pos), modern);
    let cel = frame.flags.x > 0.5;
    let ember_on = frame.flags.y > 0.5;
    let time = frame.eye_time.w;
    let gn = normalize(in.world_normal);
    if (modern) {
        // A step off the surface: both faces of a wall know which side they are on.
        room_id = room_of(in.world_pos + gn * 0.1);
    }
    let room = room_id >= 0;
    if (room) {
        room_kind = frame.rooms[room_id * 3 + 2];
        room_y = in.world_pos.y - frame.rooms[room_id * 3].y - 0.12;
    }
    let v = normalize(frame.eye_time.xyz - in.world_pos);
    let view_dist = length(frame.eye_time.xyz - in.world_pos);

    // Surface coordinates in metres, picked by the direction the surface faces.
    let an = abs(in.tex_normal);
    var uv = in.tex_pos.xy;
    var half = in.dims.xy;
    if (an.y > an.x && an.y >= an.z) {
        uv = in.tex_pos.xz;
        half = in.dims.xz;
    } else if (an.x > an.z) {
        uv = in.tex_pos.zy;
        half = in.dims.zy;
    }
    // Wood grain follows the long side of a board.
    if ((kind == S_TIMBER || kind == S_GIRDER) && unit && half.x > half.y) {
        uv = uv.yx;
        half = half.yx;
    }
    // Barrels wrap their staves around.
    if ((kind == S_BARREL || kind == S_DRUM) && an.y < 0.5) {
        uv = vec2<f32>(atan2(in.tex_pos.z, in.tex_pos.x) * in.dims.x, in.tex_pos.y);
    }
    let dpx = dpdx(in.world_pos);
    let dpy = dpdy(in.world_pos);
    let dux = dpdx(uv);
    let duy = dpdy(uv);
    let px = clamp(max(length(dpx), length(dpy)) * 0.55 + min(length(dpx), length(dpy)) * 0.45, 0.0004, 2.0);

    // Iron gates are bars, not a slab: cut the holes out.
    if (kind == S_GATE) {
        let bar = abs(fract(uv.x / 0.25 + 0.5) - 0.5) * 0.25;
        let rail = abs(fract(uv.y / 0.72 + 0.5) - 0.5) * 0.72;
        let frame_e = min(half.x - abs(uv.x), half.y - abs(uv.y));
        if (bar > 0.030 && rail > 0.038 && frame_e > 0.07 && an.z > 0.5) {
            discard;
        }
    }
    // Spilled oil has a ragged edge.
    var oil_edge = 0.0;
    if (kind == S_OIL) {
        let r = length(in.tex_pos.xz) / max(in.dims.x, 0.01);
        let ang = atan2(in.tex_pos.z, in.tex_pos.x);
        let rag = 0.90 + 0.10 * sin(ang * 3.0 + seed * 9.0) * sin(ang * 5.0 + 1.0) - 0.14 * vnoise(in.tex_pos.xz * 1.9 + 4.0);
        if (r > rag) {
            discard;
        }
        oil_edge = smoothstep(rag - 0.05, rag, r);
    }

    // A blast door raised above head height: the way out stays visible under it.
    if (kind == S_BLASTDOOR && an.y < 0.5 && uv.y < half.y * 0.12 && half.x - abs(in.tex_pos.x) > 0.07) {
        discard;
    }
    // Fences and railings: steel wire with air between.
    if (kind == S_MESH) {
        if (seed < 0.5) {
            let a = abs(fract((uv.x + uv.y) / 0.11) - 0.5) * 0.11;
            let c = abs(fract((uv.x - uv.y) / 0.11) - 0.5) * 0.11;
            let e = min(half.x - abs(uv.x), half.y - abs(uv.y));
            if (min(a, c) > 0.007 + px * 0.35 && e > 0.022) {
                discard;
            }
        } else {
            let a = abs(fract(uv.x / 0.13) - 0.5) * 0.13;
            let e = half.y - abs(uv.y);
            if (a > 0.011 + px * 0.25 && e > 0.03) {
                discard;
            }
        }
    }
    // Pictograms: which one and a random number travel in the seed.
    var paint = 0.0;
    let which = i32(floor(seed * 16.0));
    if (kind == S_MARK || kind == S_SIGN) {
        var g = uv;
        if (an.y > 0.5) {
            g.y = -g.y;
        }
        let r = fract(seed * 16.0);
        paint = glyph(which, g / min(half.x, half.y), g, half, r);
        if (kind == S_MARK) {
            // Paint and chalk wear off, scars do not.
            let wear = vnoise(in.world_pos.xz * 7.0 + in.world_pos.yy * 5.0) * 0.6 + vnoise(in.world_pos.xz * 31.0 + in.world_pos.yy * 29.0) * 0.4;
            let bald = select(smoothstep(0.50, 0.56, wear), 0.0, which == 4 || which == 7);
            if (paint * (1.0 - bald) < 0.3 || (abs(in.tex_normal.z) < 0.5 && an.y < 0.5)) {
                discard;
            }
        }
    }

    level_box = in.mat_meta.x < 99.5;
    var s = surface(kind, uv, half, unit, px, seed, an.y);
    if (kind == S_BALLAST) {
        s = s_ballast(in.world_pos.xz, in.dims, in.tex_pos, px);
    } else if (kind == S_WATER) {
        // Slow river: two trains of ripples crossing.
        let q = in.world_pos.xz;
        let a = vnoise(q * vec2<f32>(0.7, 2.6) + vec2<f32>(time * 0.22, 0.0)) - 0.5;
        let b2 = vnoise(q * vec2<f32>(1.9, 5.1) - vec2<f32>(time * 0.35, 1.0)) - 0.5;
        s.grad = vec2<f32>(b2, a) * 0.16 * clamp(1.4 - px * 6.0, 0.15, 1.0);
        s.ink = smoothstep(0.24, 0.34, a + b2 * 0.6) * 0.5;
    }
    if (kind == S_MARK) {
        s.gloss = 0.2;
        if (which == 4) {
            s.tone = 0.10;
        } else if (which == 7) {
            s.tone = paint;
        }
    } else if (kind == S_SIGN) {
        let e = min(half.x - abs(uv.x), half.y - abs(uv.y));
        let dirt = fbm(uv * 3.0 + in.world_pos.yy);
        s.tone = (1.0 - 0.5 * smoothstep(0.45, 0.75, dirt)) * mix(1.0, 0.09, paint);
        if (which == 13 && in.base_ember.w > -0.5) {
            // Chalk on a black board.
            s.tone = mix(0.13, 1.5, paint);
        }
        s.ink = ink_line(abs(e - 0.02), 0.006, px) * 0.8;
        s.gloss = 0.3;
    }

    if (kind == S_CLOTH && gn.y < -0.5) {
        // A lamp right under a canvas roof would turn every fold into a ray.
        s.grad = s.grad * 0.08;
        s.tone = mix(s.tone, 0.72, 0.65);
        s.ink = s.ink * 0.5;
    } else if (gn.y < -0.5) {
        s.grad = s.grad * 0.2;
    }
    if (kind == S_GRASS && an.y < 0.5) {
        // Steep banks: long grass hanging down, drawn in strokes.
        let blade = vnoise(vec2<f32>(uv.x * 17.0 + vnoise(uv * 2.0) * 2.0, uv.y * 1.8));
        let fine = vnoise(vec2<f32>(uv.x * 47.0, uv.y * 3.1 + 5.0));
        let near = clamp(1.0 - px * 16.0, 0.0, 1.0);
        s.tone = 0.62 + (blade - 0.5) * 0.35 + (fine - 0.5) * 0.25 * near;
        s.ink = smoothstep(0.66, 0.80, fine) * near * 0.7;
        s.grad = vec2<f32>((blade - 0.5) * 0.3, 0.0);
    }

    // Tilt the lighting normal by the surface relief.
    var n = gn;
    let det = dux.x * duy.y - duy.x * dux.y;
    if (abs(det) > 1e-12) {
        let t = (dpx * duy.y - dpy * dux.y) / det;
        let b = (dpy * dux.x - dpx * duy.x) / det;
        let tl = max(length(t), 0.0001);
        let bl = max(length(b), 0.0001);
        n = normalize(gn - t / tl * s.grad.x - b / bl * s.grad.y);
    }

    let luma = luma_of(in.base_ember.xyz);
    var alb = vec3<f32>(luma * 0.95, luma * 0.985, luma * 1.05) * 0.44;
    // Keep a hint of leather, skin and brass on people.
    if (kind == S_CHARACTER) {
        alb = mix(alb, in.base_ember.xyz * 0.44, 0.45) * 1.35;
    }
    if (kind == S_TIMBER || kind == S_CRATE || kind == S_BARREL || kind == S_PANELDOOR || (kind == S_ROOMFLOOR && room_kind.w > 1.5 && room_kind.w < 2.5)) {
        alb = alb * vec3<f32>(1.05, 0.985, 0.90);
    }
    if (kind == S_RIFTROCK) {
        // Black glass: only its edges catch the light.
        alb = min(alb, vec3<f32>(0.16)) * vec3<f32>(0.42, 0.44, 0.50);
        s.gloss = 0.55;
    }
    alb = alb * max(s.tone, 0.02);

    // Grime: damp dark feet on walls, streaks under the tops.
    let built = kind == S_WALL || kind == S_DRESSED || kind == S_PLASTER || kind == S_TIMBER || kind == S_CRATE || kind == S_SANDBAG
        || kind == S_CONCRETE || kind == S_CORRUGATED || kind == S_SHUTTER || kind == S_STEELDOOR;
    if (built && an.y < 0.7) {
        let clean = select(1.0, 0.12, room);
        let damp = in.world_pos.y - 0.35 * vnoise(in.world_pos.xz * 1.7 + in.world_pos.yy * 0.2);
        alb = alb * mix(1.0 - 0.64 * clean, 1.0, smoothstep(-0.12, 0.85, damp));
        let streak = vnoise(vec2<f32>((in.world_pos.x + in.world_pos.z) * 3.2, in.world_pos.y * 0.35));
        alb = alb * mix(1.0, 1.0 - 0.32 * clean, smoothstep(0.55, 0.85, streak));
        s.gloss = max(s.gloss, 0.45 * clean * (1.0 - smoothstep(0.0, 0.9, damp)));
    }
    if (kind == S_SKYLINE) {
        alb = alb * 0.20;
    }
    if (kind == S_TOWER) {
        alb = alb * 0.34;
    }
    alb = alb * (1.0 - s.ink * 0.93);
    s.gloss = s.gloss * (1.0 - s.ink * 0.8);

    // Cold sky from above, a little bounce from the street, moon as the key light.
    let sky_fill = mix(vec3<f32>(0.060, 0.064, 0.074), vec3<f32>(0.155, 0.180, 0.225), n.y * 0.5 + 0.5);
    var light = select(sky_fill, mix(vec3<f32>(0.175, 0.172, 0.168), vec3<f32>(0.540, 0.538, 0.528), n.y * 0.5 + 0.5), modern);
    var spec = vec3<f32>(0.0);

    let ml = normalize(-frame.moon_dir.xyz);
    // Noon: warm neutral sun, bright open sky, so shadows are crisp but never black.
    // The bright street throws the sun back on walls that face away from it.
    light = mix(light, mix(vec3<f32>(1.02, 0.985, 0.930), vec3<f32>(0.90, 0.92, 0.95), n.y * 0.5 + 0.5), day);
    if (room) {
        // Under a roof the light comes from the windows, and walls throw the lamps back.
        let to_window = length(in.world_pos.xz - vec2<f32>(frame.rooms[room_id * 3].w, frame.rooms[room_id * 3 + 1].w));
        let open = exp(-to_window * 0.11) * (0.86 + 0.14 * n.y);
        let bounce = mix(vec3<f32>(0.042, 0.046, 0.054), mix(vec3<f32>(0.135, 0.130, 0.120), vec3<f32>(0.38, 0.365, 0.34), day), room_kind.x);
        light = bounce * (0.90 + 0.10 * n.y) + mix(vec3<f32>(0.150, 0.158, 0.176), vec3<f32>(0.88, 0.86, 0.80), day) * open;
        let front = frame.rooms[room_id * 3 + 1].w;
        if (day > 0.01 && abs(front - frame.rooms[room_id * 3].z) < 1.2) {
            // Morning sun through the panes that look at the square: long patches over floor,
            // tables and people. Lower than the sun outside, or the awning would take it all.
            let beam = vec3<f32>(0.40, 0.50, -0.77);
            let run = max(in.world_pos.z - front, 0.0) / 0.77;
            let hit = in.world_pos + beam * run;
            let tall = hit.y - frame.rooms[room_id * 3].y;
            let bar = abs(fract(hit.x / 1.5) - 0.5) * 1.5;
            let blur = 0.02 + 0.012 * run;
            let pane = smoothstep(0.95 - blur, 0.95 + blur, tall) * (1.0 - smoothstep(2.35 - blur, 2.35 + blur, tall))
                * (1.0 - smoothstep(0.70 - blur, 0.70 + blur, bar))
                * smoothstep(frame.rooms[room_id * 3].x + 0.5, frame.rooms[room_id * 3].x + 0.6, hit.x)
                * (1.0 - smoothstep(frame.rooms[room_id * 3 + 1].x - 0.6, frame.rooms[room_id * 3 + 1].x - 0.5, hit.x));
            light = light + vec3<f32>(1.85, 1.70, 1.42) * (day * pane * smoothstep(0.0, 0.5, dot(n, beam)) * step(0.05, run));
        }
        // Without current the eye gets used to the dark: cold light from above and from the side
        // of the windows gives every wall, edge and step a tone of its own.
        let unlit = (1.0 - smoothstep(0.25, 0.95, room_kind.x)) * (1.0 - day) * (1.0 - 0.72 * smoothstep(0.35, 0.85, open));
        if (unlit > 0.0) {
            let w = vec3<f32>(frame.rooms[room_id * 3].w, in.world_pos.y + 0.6, frame.rooms[room_id * 3 + 1].w) - in.world_pos;
            let inlet = normalize(select(vec3<f32>(0.5, 0.5, 0.3), w, to_window < 1000.0));
            let side = 0.5 + 0.5 * dot(n, inlet);
            light = light + unlit * (vec3<f32>(0.172, 0.187, 0.214) * (0.45 + 0.35 * max(n.y, 0.0) + 0.75 * side * side)
                + vec3<f32>(0.33, 0.355, 0.40) * open * side * side);
        }
    }
    let moon_col = mix(select(vec3<f32>(0.62, 0.74, 0.98), vec3<f32>(1.06, 1.04, 0.99), modern), vec3<f32>(3.60, 3.42, 3.08), day);
    var in_shade = 1.0;
    let facing = max(dot(n, ml), 0.0);
    if (dot(gn, ml) > 0.0) {
        let vis = moon_visibility(in.world_pos, gn);
        in_shade = 1.0 - vis;
        light = light + moon_col * select(facing, bands(facing), cel) * vis * 0.86;
        spec = spec + moon_col * gloss_spec(n, v, ml, s.gloss) * vis * 0.55;
    }

    let count = min(frame.light_count.x, 8u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let lp = frame.lights[i].pos_radius;
        let lc = frame.lights[i].color_intensity;
        // Only the two nearest lamps are stopped by walls. The others stay in their own room.
        let home = frame.light_rooms[i / 4u][i % 4u];
        if (f32(i) >= frame.flags2.z && home > -1.5 && i32(round(home)) != room_id) {
            continue;
        }
        let to_l = lp.xyz - in.world_pos;
        let d2 = dot(to_l, to_l);
        if (d2 >= lp.w * lp.w) {
            continue;
        }
        let dist = max(sqrt(d2), 0.05);
        let l = to_l / dist;
        let k = d2 / (lp.w * lp.w);
        let win = (1.0 - k) * (1.0 - k);
        var att = win / (0.62 + d2 * 0.24);
        let g = dot(gn, l);
        // Wrap a little so rounded and rough things still catch the lamp.
        let ndl = max((dot(n, l) + 0.12) / 1.12, 0.0) * smoothstep(-0.05, 0.12, g);
        if (ndl <= 0.0) {
            continue;
        }
        // A lamp close under a ceiling throws no clean shadows along it, only torn rays.
        let along = select(1.0, smoothstep(0.15, 0.55, g), gn.y < -0.5);
        att = att * mix(1.0, lamp_visibility(i, in.world_pos, gn), along);
        var col = lc.xyz;
        if (!ember_on) {
            col = vec3<f32>(luma_of(lc.xyz));
        } else {
            // Fire is amber close by and fades to neutral grey, so the street is lit, not painted.
            let grey = vec3<f32>(luma_of(lc.xyz) * 1.12);
            col = mix(grey, lc.xyz * vec3<f32>(1.08, 1.0, 1.0), 0.46 + 0.40 * win);
        }
        let shade = select(ndl, mix(ndl, bands(ndl), 0.72), cel);
        light = light + col * (lc.w * att * shade * 1.45);
        spec = spec + col * (gloss_spec(n, v, l, s.gloss) * lc.w * att * 0.9);
        if (gn.y > 0.8 && s.gloss > 0.3) {
            // Lamps smear into long streaks on a wet street.
            let r = reflect(-v, normalize(mix(n, gn, 0.55)));
            let az = 1.0 - dot(normalize(r.xz + vec2<f32>(0.0001, 0.0)), normalize(l.xz + vec2<f32>(0.0001, 0.0)));
            let el = r.y - l.y;
            let wet = (s.gloss - 0.3) * (s.gloss - 0.3) * 2.0;
            spec = spec + col * (exp(-az * 190.0 - el * el * 16.0) * wet * select(1.0, 0.5, kind == S_OIL) * lc.w * win * 0.42 * lamp_visibility(i, in.world_pos, gn));
        }
    }

    var color = alb * light + spec * (1.0 - 0.6 * f32(kind == S_CHARACTER));

    // Puddles, oil and glass pick up the sky at low angles.
    if (s.gloss > 0.7) {
        // Walls all around stay dark in the reflection, only the open sky above shows.
        let fr = 0.06 + 0.94 * pow(1.0 - max(dot(n, v), 0.0), 4.0);
        let up = reflect(-v, n).y;
        let sky_seen = smoothstep(0.10, 0.55, up + 0.22 * (vnoise(in.world_pos.xz * 0.8) - 0.5));
        let above = mix(vec3<f32>(0.14, 0.17, 0.22), vec3<f32>(0.62, 0.63, 0.64) * select(1.0, 0.35, room), day);
        color = color + mix(vec3<f32>(0.010, 0.012, 0.017) + 0.10 * day, above, sky_seen) * fr * (s.gloss - 0.7) * select(3.3, 1.3, kind == S_OIL);
    }
    if (kind == S_OIL) {
        color = color + vec3<f32>(0.05, 0.055, 0.065) * oil_edge;
        // Slow pale rings on black: spilled oil, not water, and seen at a glance.
        let q = in.tex_pos.xz;
        let film = fract((length(q) + 0.5 * fbm(q * 1.4 + vec2<f32>(time * 0.03, 0.0))) * 3.2);
        color = color + vec3<f32>(0.060, 0.063, 0.070) * (1.0 + 1.6 * day) * smoothstep(0.42, 0.5, film) * (1.0 - smoothstep(0.62, 0.70, film));
    }

    if (cel) {
        // Ink fills the shadows with strokes. Lit areas stay clean.
        let lum = luma_of(light);
        var dark = 1.0 - smoothstep(0.08, 0.42, lum);
        if (room) {
            dark = dark * (0.45 + 0.55 * smoothstep(0.0, 0.35, room_kind.x));
        }
        // By day shadows are light grey, so ink says where they are.
        dark = max(dark, day * (0.30 * in_shade + 0.22 * (1.0 - smoothstep(0.0, 0.25, facing))) * select(1.0, 0.45, room));
        if (kind == S_SKYLINE || kind == S_WINDOW || kind == S_OIL || kind == S_TOWER || kind == S_BULWARK || kind == S_PANE || kind == S_WATER) {
            dark = 0.0;
        }
        if (kind == S_COBBLE || kind == S_ASPHALT || kind == S_PAVING || (kind >= S_GRASS && kind <= S_BALLAST) || kind == S_FIELD) {
            dark = dark * 0.55;
        }
        if (kind == S_CLOTH || kind == S_HANGING) {
            dark = dark * 0.45;
        }
        if (room && (kind == S_ROOMWALL || kind == S_ROOMFLOOR)) {
            // Close to the eye long strokes on a plain ceiling look like finger prints.
            dark = dark * select(0.42, 0.0, gn.y < -0.5);
        } else if (gn.y < -0.5) {
            dark = dark * 0.25;
        }
        dark = dark * clamp(1.0 - (view_dist - 14.0) / 22.0, 0.0, 1.0);
        if (dark > 0.02) {
            color = color * (1.0 - 0.46 * hatch(uv, px, dark));
        }
    }

    // Cold rim so people and monsters stand out from the dark.
    let rim = pow(clamp(1.0 - max(dot(gn, v), 0.0), 0.0, 1.0), 2.6);
    var rim_k = select(0.05, 0.42, kind == S_CHARACTER);
    if (room && day < 0.5) {
        // In a room without current the outline is all there is to see.
        rim_k = rim_k * (1.0 + 2.2 * (1.0 - smoothstep(0.02, 0.35, room_kind.x)));
    }
    color = color + vec3<f32>(0.115, 0.138, 0.180) * rim * rim_k * (0.45 + 0.55 * max(gn.y + 0.5, 0.0));

    var own_light = 0.0;
    let ember = in.base_ember.w;
    if ((kind == S_LAMP || kind == S_SWINGLAMP) && ember <= 0.0) {
        // Cold surgical lamp. Off in daylight, except under a roof.
        let c = 1.0 - clamp(length(in.tex_pos / max(in.dims, vec3<f32>(0.01))) * 0.62, 0.0, 1.0);
        let on = select(1.0 - 0.75 * day, 0.04 + 0.96 * room_kind.x, room);
        color = select(vec3<f32>(0.72, 0.80, 0.92), vec3<f32>(1.45, 1.36, 1.20), room) * luma * (0.5 + 1.3 * c) * on;
        own_light = 0.8 * on;
    }
    if (s.glow > 0.0) {
        // Pale and dim: a sign of life, never a signal.
        color = color + vec3<f32>(0.150, 0.158, 0.150) * s.glow * (1.0 - day) * (1.0 - s.ink) * select(1.0, 0.7, kind == S_TOWER);
        own_light = 0.35 * s.glow * (1.0 - day);
    }
    if (kind == S_BEACON) {
        // A lamp turning behind amber glass, one round in about five seconds.
        let a = atan2(v.z, v.x) - time * 1.25 - seed * 6.2831853;
        let sweep = select(pow(0.5 + 0.5 * cos(a), 6.0), 0.35, frame.flags2.y > 0.5);
        var amber = vec3<f32>(1.0, 0.24, 0.03);
        if (!ember_on) {
            amber = vec3<f32>(luma_of(amber));
        }
        if (frame.light_count.y > 0u) {
            color = amber * (0.30 + 1.15 * sweep);
            own_light = 0.55 + 0.45 * sweep;
        } else {
            // Calm day: dark glass. Ember is kept for the alarm.
            color = color * 0.8;
        }
    } else if (kind == S_BLASTDOOR && ember > 0.0) {
        // The lower lip catches the glow from the other side.
        let lip = 1.0 - smoothstep(half.y * 0.12, half.y * 0.12 + 0.30, uv.y);
        var warm = vec3<f32>(1.0, 0.24, 0.02);
        if (!ember_on) {
            warm = vec3<f32>(luma_of(warm));
        }
        color = color + warm * lip * 0.8;
        own_light = lip * 0.7;
    } else if (kind == S_GATE && ember > 0.0 && ember_on) {
        // Heat creeps up the bars of the way out from below.
        let low = 1.0 - smoothstep(-0.9, 0.7, uv.y / max(half.y, 0.01) + 0.5 * (vnoise(uv * 4.0) - 0.5));
        let pulse = 0.85 + 0.15 * sin(time * 1.6);
        color = color + vec3<f32>(1.0, 0.20, 0.018) * low * low * 0.85 * pulse;
        own_light = low * low * 0.7;
    } else if (ember > 0.0) {
        let hot = clamp(ember * 0.30, 0.0, 1.0);
        var glow = mix(vec3<f32>(0.90, 0.17, 0.014), vec3<f32>(1.0, 0.36, 0.045), hot);
        if (!ember_on) {
            glow = vec3<f32>(luma_of(glow));
        }
        var level = 0.55 + ember * 0.75;
        if (kind == S_LAMP) {
            // Glass brighter in the middle, where the flame is.
            let c = 1.0 - clamp(length(in.tex_pos / max(in.dims, vec3<f32>(0.01))) * 0.62, 0.0, 1.0);
            level = level * (0.45 + 1.5 * c);
        }
        var k = clamp(ember * 0.9, 0.0, 1.0);
        if (kind == S_OIL) {
            level = 0.35 + 1.4 * vnoise(in.tex_pos.xz * 3.0 + vec2<f32>(0.0, time * 0.8));
            // The fire front: burning behind it, still black ahead of it. Same line as
            // `vfx::fire_line` on the CPU side.
            let a = seed * 6.2831853;
            let along = dot(in.tex_pos.xz / max(in.dims.x, 0.01), vec2<f32>(cos(a), sin(a))) * 0.5 + 0.5;
            let front = (in.mat_meta.w - 1.0) * 1.15 - along - 0.10 * (vnoise(in.tex_pos.xz * 4.0) - 0.5);
            level = level + 1.6 * exp(-abs(front) * 22.0);
            k = k * smoothstep(-0.01, 0.02, front);
        }
        if (kind == S_BARREL || kind == S_DRUM) {
            // Only a painted warning band, not a glowing barrel.
            k = (1.0 - smoothstep(0.045, 0.055, abs(uv.y))) * step(an.y, 0.5) * 0.85;
        }
        color = mix(color, glow * level, k);
        own_light = k;
    }

    if (burning) {
        // A black figure inside its own fire: only the edge is hot.
        let hot = pow(clamp(1.0 - max(dot(gn, v), 0.0), 0.0, 1.0), 1.7);
        let lick = vnoise(vec2<f32>(in.world_pos.x + in.world_pos.z, in.world_pos.y - time * 1.7) * 7.0);
        let heat = hot * (0.45 + 0.9 * lick);
        var glow = vec3<f32>(1.0, 0.27, 0.03);
        if (!ember_on) {
            glow = vec3<f32>(luma_of(glow));
        }
        color = color * 0.10 + glow * heat * 1.25;
        own_light = clamp(heat, 0.0, 0.9);
    }
    if (modern && frame.rift.w >= 0.0 && gn.y > 0.6 && abs(in.world_pos.y - frame.rift.y) < 0.6 && kind != S_CHARACTER) {
        // The street cracks around the wound, and one ring of dust runs outwards when it tears.
        let q = in.world_pos.xz - frame.rift.xz;
        let d = length(q);
        let age = frame.rift.w;
        let far = clamp(age * 3.2, 0.0, 8.5) * (1.0 + 0.5 * frame.mood.y);
        if (d < far) {
            let a = atan2(q.y, q.x) * 11.0 / 6.2831853 + (vnoise(q * 0.8 + 3.0) - 0.5) * 1.5 + (vnoise(q * 3.7) - 0.5) * 0.35;
            let gap = abs(fract(a) - 0.5) * 6.2831853 * d / 11.0;
            let wide = 0.075 * (1.0 - d / far) * smoothstep(0.2, 0.8, d);
            let split = 1.0 - smoothstep(wide - 0.012, wide + 0.012 + px, gap);
            color = color * (1.0 - 0.95 * split);
            if (ember_on) {
                let hot = split * smoothstep(4.2, 1.2, d) * smoothstep(RIFT_TEAR, RIFT_TEAR + 1.2, age);
                color = color + vec3<f32>(1.0, 0.22, 0.02) * hot * 0.75;
                own_light = max(own_light, hot * 0.7);
            }
        }
        let run = (age - RIFT_TEAR) * 24.0;
        if (run > 0.0 && run < 75.0) {
            let fade = 1.0 - run / 75.0;
            let rough = 0.8 * (vnoise(q * 0.9) - 0.5);
            let dust = exp(-pow((d - run + rough) / 1.1, 2.0)) * fade;
            let hole = exp(-pow((d - run + 2.6 + rough) / 1.5, 2.0)) * fade;
            color = mix(color * (1.0 - 0.55 * hole), vec3<f32>(0.50, 0.49, 0.47), dust * 0.6);
        }
    }

    let view_n = normalize((frame.view * vec4<f32>(gn, 0.0)).xyz);
    var out: FragmentOut;
    out.lit_color = vec4<f32>(color, own_light);
    out.normal_mat = vec4<f32>(view_n, in.mat_meta.x);
    return out;
}
