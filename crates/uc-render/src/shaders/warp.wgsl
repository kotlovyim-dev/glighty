// Frame Warp: slides the finished picture to the newest camera angle just before it is shown.
//
// Colour comes from the inked picture, so ink lines, fog and glow travel with what they belong to.
// The hero is cut out, the world behind them is warped by its depth, and the hero is put back.

struct Prep {
    // x: near, y: far, z: how many pixels an ink contour reaches around its figure
    range: vec4<f32>,
}

struct Aim {
    // View ray of an output pixel in the clip space of the drawn camera: base + x * right + y * up.
    ray: vec4<f32>,
    ray_x: vec4<f32>,
    ray_y: vec4<f32>,
    // How far the camera has moved, in the same clip space. Counts more the nearer a thing is.
    shift: vec4<f32>,
    // The same three terms for the upright plane the hero stands in.
    hero: vec4<f32>,
    hero_x: vec4<f32>,
    hero_y: vec4<f32>,
    // Pixels around the hero that also exist without them: x0, y0, x1, y1 (empty: no hero)
    rect: vec4<f32>,
    // xy: drawn size, zw: hidden border on the left and top
    size: vec4<f32>,
    // x: 1 when nothing moved, y: search radius in tiles, z: 1 to use depth, 0 for plain turning
    mode: vec4<f32>,
}

const TILE: i32 = 16;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(idx & 2u) * 2 - 1), 1.0 - f32(i32(idx & 1u) * 4), 0.0, 1.0);
}

// ---- 1. How near every pixel is (1 / metres). Contours belong to the figure they surround. ----

@group(0) @binding(0)
var<uniform> prep: Prep;
@group(0) @binding(1)
var prep_depth: texture_depth_2d;

fn nearness(d: f32) -> f32 {
    return (prep.range.y - d * (prep.range.y - prep.range.x)) / (prep.range.x * prep.range.y);
}

@fragment
fn fs_near(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let top = vec2<i32>(textureDimensions(prep_depth)) - 1;
    let r = i32(prep.range.z);
    var d = textureLoad(prep_depth, px, 0);
    d = min(d, textureLoad(prep_depth, min(px + vec2<i32>(r, 0), top), 0));
    d = min(d, textureLoad(prep_depth, max(px - vec2<i32>(r, 0), vec2<i32>(0)), 0));
    d = min(d, textureLoad(prep_depth, min(px + vec2<i32>(0, r), top), 0));
    d = min(d, textureLoad(prep_depth, max(px - vec2<i32>(0, r), vec2<i32>(0)), 0));
    return vec4<f32>(nearness(d), 0.0, 0.0, 0.0);
}

// ---- 2. Nearest and farthest thing in every tile. ----

@group(0) @binding(0)
var tile_src: texture_2d<f32>;

@fragment
fn fs_tile(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let from_px = vec2<i32>(pos.xy) * TILE;
    let top = vec2<i32>(textureDimensions(tile_src)) - 1;
    var hi = 0.0;
    var lo = 1.0e6;
    for (var y = 0; y < TILE; y = y + 1) {
        for (var x = 0; x < TILE; x = x + 1) {
            let a = textureLoad(tile_src, min(from_px + vec2<i32>(x, y), top), 0).r;
            hi = max(hi, a);
            lo = min(lo, a);
        }
    }
    return vec4<f32>(hi, lo, 0.0, 0.0);
}

// ---- 3. The same over all tiles this much movement can reach. ----

@group(0) @binding(0)
var<uniform> aim: Aim;
@group(0) @binding(1)
var reach_src: texture_2d<f32>;

@fragment
fn fs_reach(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(pos.xy);
    let top = vec2<i32>(textureDimensions(reach_src)) - 1;
    let r = i32(aim.mode.y);
    var out = vec2<f32>(0.0, 1.0e6);
    for (var y = -r; y <= r; y = y + 1) {
        for (var x = -r; x <= r; x = x + 1) {
            let t = textureLoad(reach_src, clamp(c + vec2<i32>(x, y), vec2<i32>(0), top), 0).rg;
            out = vec2<f32>(max(out.x, t.x), min(out.y, t.y));
        }
    }
    return vec4<f32>(out, 0.0, 0.0);
}

// ---- 4. The warp. ----

@group(0) @binding(1)
var samp: sampler;
// The finished picture, and around the hero the same picture without them.
@group(0) @binding(2)
var full_tex: texture_2d<f32>;
@group(0) @binding(3)
var world_tex: texture_2d<f32>;
@group(0) @binding(4)
var near_tex: texture_2d<f32>;
@group(0) @binding(5)
var reach_tex: texture_2d<f32>;
@group(0) @binding(6)
var full_depth: texture_depth_2d;
@group(0) @binding(7)
var world_depth: texture_depth_2d;
@group(0) @binding(8)
var<uniform> warp_prep: Prep;

fn to_px(clip: vec4<f32>) -> vec2<f32> {
    return (vec2<f32>(clip.x, -clip.y) / clip.w * 0.5 + 0.5) * aim.size.xy;
}

fn on_picture(px: vec2<f32>) -> vec2<i32> {
    return vec2<i32>(clamp(px, vec2<f32>(0.0), aim.size.xy - 1.0));
}

fn near_at(px: vec2<f32>) -> f32 {
    return textureLoad(near_tex, on_picture(px), 0).r;
}

// The outermost pixels of the rectangle are left out: their ink looked at neighbours outside it.
fn around_hero(px: vec2<f32>) -> bool {
    return all(px >= aim.rect.xy + 8.0) && all(px <= aim.rect.zw - 8.0);
}

fn world_tap(px: vec2<f32>, hero: bool) -> vec3<f32> {
    let uv = clamp(px, vec2<f32>(0.5), aim.size.xy - 0.5) / aim.size.xy;
    if (hero) {
        return textureSampleLevel(world_tex, samp, uv, 0.0).rgb;
    }
    return textureSampleLevel(full_tex, samp, uv, 0.0).rgb;
}

// Catmull-Rom in five taps: plain linear filtering would blur the ink as soon as the camera turns.
fn world_colour(px: vec2<f32>) -> vec3<f32> {
    let hero = around_hero(px);
    let c = floor(px - 0.5) + 0.5;
    let f = px - c;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let p12 = c + w2 / w12;
    let mid = world_tap(p12, hero);
    let a = world_tap(vec2<f32>(p12.x, c.y - 1.0), hero);
    let b = world_tap(vec2<f32>(c.x - 1.0, p12.y), hero);
    let d = world_tap(vec2<f32>(c.x + 2.0, p12.y), hero);
    let e = world_tap(vec2<f32>(p12.x, c.y + 2.0), hero);
    let ka = w12.x * w0.y;
    let kb = w0.x * w12.y;
    let km = w12.x * w12.y;
    let kd = w3.x * w12.y;
    let ke = w12.x * w3.y;
    let sum = (a * ka + b * kb + mid * km + d * kd + e * ke) / (ka + kb + km + kd + ke);
    // No halos beside ink lines.
    let lo = min(mid, min(min(a, b), min(d, e)));
    let hi = max(mid, max(max(a, b), max(d, e)));
    return clamp(sum, lo, hi);
}

// Places a hair beside the middle of a pixel mean that pixel. Filtering works in steps of 1/256.
fn settle(px: vec2<f32>) -> vec2<f32> {
    let middle = floor(px) + 0.5;
    return select(px, middle, abs(px - middle) < vec2<f32>(0.004));
}

struct Found {
    px: vec2<f32>,
    // Nearness of what was found, seen from the drawn camera.
    near: f32,
}

// Follows one output pixel into the depth of the drawn picture, from near to far, until it meets
// a surface. Pixels that were hidden are filled from what lies behind.
fn search(ray: vec4<f32>) -> Found {
    let far_px = to_px(ray);
    if (aim.mode.z < 0.5) {
        return Found(far_px, near_at(far_px));
    }
    let range = textureLoad(reach_tex, on_picture(far_px) / TILE, 0).rg;
    let w_near = range.x * 1.02 + 0.0002;
    let w_far = range.y * 0.98;
    let start = to_px(ray + w_near * aim.shift);
    let end = to_px(ray + w_far * aim.shift);
    let steps = clamp(ceil(distance(start, end) * 0.5), 1.0, 32.0);

    var before = w_near;
    var fill = start;
    var in_front = true;
    for (var i = 1.0; i <= steps; i = i + 1.0) {
        let w = mix(w_near, w_far, i / steps);
        let clip = ray + w * aim.shift;
        let px = to_px(clip);
        let a = near_at(px);
        if (a < w / clip.w) {
            // Still in front of everything here.
            in_front = true;
            before = w;
            fill = px;
            continue;
        }
        if (!in_front) {
            continue;
        }
        // Passed through something between the last step and this one.
        var lo = w;
        var hi = before;
        var hit = a;
        var hit_w = clip.w;
        var edge = fill;
        for (var k = 0; k < 3; k = k + 1) {
            let m = 0.5 * (lo + hi);
            let c = ray + m * aim.shift;
            let q = to_px(c);
            let n = near_at(q);
            if (n >= m / c.w) {
                lo = m;
                hit = n;
                hit_w = c.w;
            } else {
                hi = m;
                edge = q;
            }
        }
        let expect = lo / hit_w;
        if (hit - expect <= expect * 0.03 + 1.5 * (hi - lo) + 0.0002) {
            return Found(to_px(ray + hit * hit_w * aim.shift), hit);
        }
        // Went behind an edge. Whatever comes next is hidden, unless the far side opens up.
        in_front = false;
        fill = edge;
    }
    if (in_front) {
        return Found(end, near_at(end));
    }
    return Found(fill, near_at(fill));
}

@fragment
fn fs_warp(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    if (aim.mode.x > 0.5) {
        return vec4<f32>(textureLoad(full_tex, vec2<i32>(pos.xy + aim.size.zw), 0).rgb, 1.0);
    }
    let inner = aim.size.xy - 2.0 * aim.size.zw;
    let ndc = vec2<f32>(pos.x / inner.x * 2.0 - 1.0, 1.0 - pos.y / inner.y * 2.0);
    let found = search(aim.ray + ndc.x * aim.ray_x + ndc.y * aim.ray_y);
    var color = world_colour(settle(found.px));

    let hero_px = settle(to_px(aim.hero + ndc.x * aim.hero_x + ndc.y * aim.hero_y));
    if (around_hero(hero_px)) {
        let at = on_picture(hero_px);
        let hero_d = textureLoad(full_depth, at, 0);
        let hero_near = (warp_prep.range.y - hero_d * (warp_prep.range.y - warp_prep.range.x))
            / (warp_prep.range.x * warp_prep.range.y);
        // Something close may have slid in front of the hero.
        let covered = found.near > hero_near * 1.08;
        let uv = hero_px / aim.size.xy;
        let with_hero = textureSampleLevel(full_tex, samp, uv, 0.0).rgb;
        if (hero_d < textureLoad(world_depth, at, 0)) {
            if (!covered) {
                color = with_hero;
            }
        } else if (!covered) {
            // Ink contour and contact shadow the hero leaves on what is around them.
            let without = textureSampleLevel(world_tex, samp, uv, 0.0).rgb;
            color = color * min((with_hero + 0.0005) / (without + 0.0005), vec3<f32>(1.0))
                + max(with_hero - without, vec3<f32>(0.0));
        }
    }
    return vec4<f32>(color, 1.0);
}
