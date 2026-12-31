struct PointLight {
    pos_radius: vec4<f32>,
    color_intensity: vec4<f32>,
}

struct FrameUniforms {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    moon_dir: vec4<f32>,
    // x: cel_banding (0/1), y: ember_accent (0/1), z: near, w: far
    flags: vec4<f32>,
    light_count: vec4<u32>,
    lights: array<PointLight, 8>,
}

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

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
    @location(10) mat_meta: vec4<f32>,
}

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) view_normal: vec3<f32>,
    @location(3) base_color: vec3<f32>,
    @location(4) ember_intensity: f32,
    @location(5) material_id: f32,
}

struct FragmentOut {
    @location(0) lit_color: vec4<f32>,
    @location(1) normal_mat: vec4<f32>,
}

@vertex
fn vs_main(v: VertexIn, inst: InstanceIn) -> VertexOut {
    let model = mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
    let norm_mat = mat3x3<f32>(inst.norm_0.xyz, inst.norm_1.xyz, inst.norm_2.xyz);

    let world_p = model * vec4<f32>(v.position, 1.0);
    let world_n = normalize(norm_mat * v.normal);
    let view_n = normalize((frame.view * vec4<f32>(world_n, 0.0)).xyz);

    var out: VertexOut;
    out.clip_pos = frame.view_proj * world_p;
    out.world_pos = world_p.xyz;
    out.world_normal = world_n;
    out.view_normal = view_n;
    out.base_color = inst.base_color_ember.xyz;
    out.ember_intensity = inst.base_color_ember.w;
    out.material_id = inst.mat_meta.x;
    return out;
}

fn cel_step(ndotl: f32) -> f32 {
    if (ndotl > 0.62) {
        return 1.0;
    } else if (ndotl > 0.25) {
        return 0.44;
    } else if (ndotl > 0.02) {
        return 0.16;
    }
    return 0.035;
}

fn hatch_pattern(px: vec2<f32>, shadow_strength: f32) -> f32 {
    let diag1 = sin((px.x + px.y) * 0.95);
    let diag2 = sin((px.x - px.y) * 0.95);
    var ink = 1.0;
    if (shadow_strength > 0.50 && diag1 > 0.62) {
        ink = 0.45;
    }
    if (shadow_strength > 0.80 && diag2 > 0.52) {
        ink = 0.18;
    }
    return ink;
}

@fragment
fn fs_main(in: VertexOut) -> FragmentOut {
    let n = normalize(in.world_normal);
    let l_dir = normalize(-frame.moon_dir.xyz);
    let ndotl = max(dot(n, l_dir), 0.0);

    let cel_enabled = frame.flags.x > 0.5;
    let ember_enabled = frame.flags.y > 0.5;

    // Linear near-monochrome cool charcoal base calibrated for sRGB output.
    let luma = dot(in.base_color, vec3<f32>(0.299, 0.587, 0.114));
    let mono = vec3<f32>(luma * 0.94, luma * 0.97, luma * 1.04) * 0.26;

    var key_shade = ndotl;
    if (cel_enabled) {
        key_shade = cel_step(ndotl);
    }

    // Heavy graphic-novel black ink shadows with crisp comic cross-hatching.
    var color = mono * (0.04 + 0.96 * key_shade);
    if (cel_enabled) {
        let shadow_amt = 1.0 - key_shade;
        color = color * hatch_pattern(in.clip_pos.xy, shadow_amt);
    }

    // Crisp rim highlight so silhouettes separate cleanly against dark ink alleys.
    let rim = pow(clamp(1.0 - max(dot(normalize(in.view_normal), vec3<f32>(0.0, 0.0, 1.0)), 0.0), 0.0, 1.0), 2.8);
    color = color + mono * rim * 0.32;

    // Tight dynamic point lights: cast warm contrast near flames/Rifts without tinting the whole street peach.
    let count = min(frame.light_count.x, 8u);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let lp = frame.lights[i].pos_radius;
        let lc = frame.lights[i].color_intensity;
        let to_l = lp.xyz - in.world_pos;
        let dist = length(to_l);
        if (dist < lp.w && dist > 0.001) {
            let lvec = to_l / dist;
            let fall = clamp(1.0 - dist / lp.w, 0.0, 1.0);
            let atten = pow(fall, 2.8);
            var p_ndotl = max(dot(n, lvec), 0.0);
            if (cel_enabled) {
                p_ndotl = select(0.10, select(0.55, 1.0, p_ndotl > 0.55), p_ndotl > 0.14);
            }
            var light_col = lc.xyz;
            if (!ember_enabled) {
                let ll = dot(light_col, vec3<f32>(0.299, 0.587, 0.114));
                light_col = vec3<f32>(ll);
            } else {
                // Keep outer spill subtly warm charcoal; reserve saturated orange for close proximity.
                let neutral = vec3<f32>(dot(light_col, vec3<f32>(0.299, 0.587, 0.114)));
                light_col = mix(neutral * 0.85, vec3<f32>(1.0, 0.22, 0.02), clamp(fall * 1.1, 0.0, 1.0));
            }
            color = color + light_col * (lc.w * atten * p_ndotl * 0.28);
        }
    }

    // Selective vivid burnt ember orange strictly on gameplay-critical objects.
    if (ember_enabled && in.ember_intensity > 0.0) {
        let ember_deep = vec3<f32>(0.92, 0.13, 0.008);
        let ember_hot = vec3<f32>(1.0, 0.36, 0.025);
        let hot_mask = clamp(in.ember_intensity * 0.20 + rim * 0.35, 0.0, 1.0);
        let glow_col = mix(ember_deep, ember_hot, hot_mask);
        color = glow_col * (0.55 + in.ember_intensity * 0.52);
    }

    var out: FragmentOut;
    out.lit_color = vec4<f32>(color, 1.0);
    out.normal_mat = vec4<f32>(normalize(in.view_normal), in.material_id);
    return out;
}
