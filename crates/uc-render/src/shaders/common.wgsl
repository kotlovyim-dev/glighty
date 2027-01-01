// Shared by the geometry, effects and post passes (prepended to each shader source).

struct PointLight {
    pos_radius: vec4<f32>,
    color_intensity: vec4<f32>,
}

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    moon_view_proj: mat4x4<f32>,
    // xyz: camera position, w: visual time in seconds
    eye_time: vec4<f32>,
    // xyz: direction the moonlight travels
    moon_dir: vec4<f32>,
    // x: cel_banding (0/1), y: ember_accent (0/1), z: near, w: far
    flags: vec4<f32>,
    // x: shadows (0/1), y: reduced_flash (0/1), z: number of point lights with shadows, w: fog (0/1)
    flags2: vec4<f32>,
    light_count: vec4<u32>,
    // x: daylight 0..1, y: how big the Rift has grown 0..1, zw: unused
    mood: vec4<f32>,
    // xyz: foot of the Rift, w: seconds since it began to open. -1: still shut, -2: there is none
    rift: vec4<f32>,
    // Room of each lamp, -1 outside, -2 for the lantern that shines everywhere.
    light_rooms: array<vec4<f32>, 2>,
    // light_count.z rooms, nearest first, three vectors each: lowest corner and x of the middle
    // of its windows; highest corner and z of it; (has current, owner, wall and floor pattern).
    rooms: array<vec4<f32>, 36>,
    lights: array<PointLight, 8>,
    // Six cube faces for each of the first two lights.
    cube_faces: array<mat4x4<f32>, 12>,
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    q = q + vec3<f32>(dot(q, q.yzx + vec3<f32>(33.33)));
    return fract((q.x + q.y) * q.z);
}

fn hash22(p: vec2<f32>) -> vec2<f32> {
    var q = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q = q + vec3<f32>(dot(q, q.yzx + vec3<f32>(33.33)));
    return fract((q.xx + q.yz) * q.zy);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm(p: vec2<f32>) -> f32 {
    return vnoise(p) * 0.55 + vnoise(p * 2.13 + 7.7) * 0.29 + vnoise(p * 4.41 + 3.1) * 0.16;
}

// Age of a Rift at which the crack tears open. `vfx::TEAR_AT` on the CPU side.
const RIFT_TEAR: f32 = 1.7;

fn luma_of(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

// 1 = ordinary day, 0 = invasion. The dark runs outwards from the Rift instead of dimming
// everything at once. `far`: 0 at the Rift, 1 where the dark arrives last.
fn day_after(far: f32) -> f32 {
    let grim = 1.0 - clamp(frame.mood.x, 0.0, 1.0);
    if (frame.rift.w < -1.5) {
        return 1.0 - grim;
    }
    let start = clamp(far, 0.0, 1.0) * 0.55;
    return 1.0 - smoothstep(start, start + 0.45, grim);
}

fn day_at(p: vec3<f32>) -> f32 {
    return day_after(length(p.xz - frame.rift.xz) / 170.0);
}

// Number of the room around a point, -1 under the open sky.
fn room_of(p: vec3<f32>) -> i32 {
    for (var i = 0; i < i32(frame.light_count.z); i = i + 1) {
        if (all(p > frame.rooms[i * 3].xyz) && all(p < frame.rooms[i * 3 + 1].xyz)) {
            return i;
        }
    }
    return -1;
}

fn in_room(p: vec3<f32>) -> bool {
    return room_of(p) >= 0;
}
