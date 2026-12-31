struct PostUniforms {
    // x: outlines, y: fog, z: ember_accent, w: unused
    flags: vec4<f32>,
    // x: width, y: height, z: near, w: far
    screen: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> post: PostUniforms;
@group(0) @binding(1)
var lit_tex: texture_2d<f32>;
@group(0) @binding(2)
var normal_mat_tex: texture_2d<f32>;
@group(0) @binding(3)
var depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );
    let p = pos[idx];
    var out: VsOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

fn linearize_depth(d: f32) -> f32 {
    let near = post.screen.z;
    let far = post.screen.w;
    return (near * far) / max(far - d * (far - near), 0.0001);
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn load_clamped_i(px: vec2<i32>) -> vec2<i32> {
    let max_x = i32(post.screen.x) - 1;
    let max_y = i32(post.screen.y) - 1;
    return vec2<i32>(clamp(px.x, 0, max_x), clamp(px.y, 0, max_y));
}

fn tonemap_ink_ember(c: vec3<f32>) -> vec3<f32> {
    // Preserve hue saturation in deep burnt-orange embers while rolling off highlights cleanly.
    let x = max(c, vec3<f32>(0.0));
    let mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    return clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let px = load_clamped_i(vec2<i32>(i32(in.clip_pos.x), i32(in.clip_pos.y)));
    let d_c = textureLoad(depth_tex, px, 0);
    let base_hdr = textureLoad(lit_tex, px, 0).xyz;

    let sky_top = vec3<f32>(0.008, 0.009, 0.013);
    let sky_horizon = vec3<f32>(0.026, 0.028, 0.035);
    let sky_col = mix(sky_top, sky_horizon, clamp(in.uv.y * 1.1, 0.0, 1.0));

    let is_sky = d_c >= 0.9999;
    var color = select(base_hdr, sky_col, is_sky);

    let outlines_on = post.flags.x > 0.5;
    let fog_on = post.flags.y > 0.5;
    let ember_on = post.flags.z > 0.5;

    // Distance/height ash fog applied before selective ember bloom so fire glows through mist.
    if (fog_on && !is_sky) {
        let lin_d = linearize_depth(d_c);
        let fog_factor = clamp(1.0 - exp(-0.028 * max(lin_d - 5.5, 0.0)), 0.0, 0.78);
        let ember_keep = select(1.0, 0.18, ember_on && color.r > color.b * 3.0 && color.r > 0.45);
        color = mix(color, sky_horizon, fog_factor * ember_keep);
    }

    // Selective ember bloom/glow halo from HDR neighbor taps.
    if (ember_on) {
        var glow = vec3<f32>(0.0);
        let offsets = array<vec2<i32>, 12>(
            vec2<i32>(3, 0), vec2<i32>(-3, 0),
            vec2<i32>(0, 3), vec2<i32>(0, -3),
            vec2<i32>(6, 6), vec2<i32>(-6, 6),
            vec2<i32>(6, -6), vec2<i32>(-6, -6),
            vec2<i32>(11, 0), vec2<i32>(-11, 0),
            vec2<i32>(0, 11), vec2<i32>(0, -11),
        );
        for (var i: i32 = 0; i < 12; i = i + 1) {
            let s = textureLoad(lit_tex, load_clamped_i(px + offsets[i]), 0).xyz;
            if (s.r > s.b * 3.0 && s.r > 0.45) {
                let excess = max(s - vec3<f32>(0.35), vec3<f32>(0.0));
                glow = glow + vec3<f32>(excess.r, excess.g * 0.65, excess.b * 0.35);
            }
        }
        color = color + glow * 0.065;
    }

    // Graphic-novel rough ink outlines (Roberts-Cross on depth, view normal, and material ID).
    if (outlines_on) {
        let p0 = load_clamped_i(px + vec2<i32>(0, 0));
        let p1 = load_clamped_i(px + vec2<i32>(1, 0));
        let p2 = load_clamped_i(px + vec2<i32>(0, 1));
        let p3 = load_clamped_i(px + vec2<i32>(1, 1));

        let d0 = linearize_depth(textureLoad(depth_tex, p0, 0));
        let d1 = linearize_depth(textureLoad(depth_tex, p1, 0));
        let d2 = linearize_depth(textureLoad(depth_tex, p2, 0));
        let d3 = linearize_depth(textureLoad(depth_tex, p3, 0));

        let nm0 = textureLoad(normal_mat_tex, p0, 0);
        let nm1 = textureLoad(normal_mat_tex, p1, 0);
        let nm2 = textureLoad(normal_mat_tex, p2, 0);
        let nm3 = textureLoad(normal_mat_tex, p3, 0);

        let depth_grad = max(abs(d0 - d3), abs(d1 - d2)) / max(min(d0, d3), 0.5);
        let norm_grad = max(length(nm0.xyz - nm3.xyz), length(nm1.xyz - nm2.xyz));
        let mat_edge = select(0.0, 1.0, abs(nm0.w - nm3.w) > 0.5 || abs(nm1.w - nm2.w) > 0.5);

        let brush = 0.85 + 0.35 * hash21(floor(in.clip_pos.xy * 0.5));
        let dist_fade = clamp(1.0 - (min(d0, d3) - 12.0) / 55.0, 0.32, 1.0);
        let edge_raw = max(
            smoothstep(0.035, 0.095, depth_grad * brush),
            max(smoothstep(0.28, 0.58, norm_grad * brush), mat_edge * 0.90)
        );
        let edge = edge_raw * dist_fade;

        let ink_color = vec3<f32>(0.002, 0.002, 0.003);
        color = mix(color, ink_color, clamp(edge, 0.0, 0.96));
    }

    // Subtle graphic-novel ink paper grain.
    let grain = (hash21(in.clip_pos.xy) - 0.5) * 0.008;
    let mapped = tonemap_ink_ember(color) + vec3<f32>(grain);
    return vec4<f32>(clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
