// Depth-only pass: for the moon, for lamps that cast shadows, and for the camera itself
// (so the costly ink shading runs once per pixel).

struct ShadowView {
    view_proj: mat4x4<f32>,
}

struct DepthOut {
    @invariant @builtin(position) clip_pos: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> shadow: ShadowView;

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
) -> DepthOut {
    let model = mat4x4<f32>(model_0, model_1, model_2, model_3);
    let world_p = model * vec4<f32>(position, 1.0);
    var out: DepthOut;
    out.clip_pos = shadow.view_proj * world_p;
    return out;
}

struct BodyPart {
    model: mat4x4<f32>,
    // Normal matrix, colour and material: not needed for depth.
    rest: array<vec4<f32>, 5>,
}

// Keep in step with `vs_body` in ink_ember.wgsl: the depths have to match exactly.
@group(1) @binding(0)
var<storage, read> body_parts: array<BodyPart>;

@vertex
fn vs_body(
    @location(0) position: vec3<f32>,
    @location(2) first: u32,
    @location(3) part: u32,
) -> DepthOut {
    let model = body_parts[first + part].model;
    let world_p = model * vec4<f32>(position, 1.0);
    var out: DepthOut;
    out.clip_pos = shadow.view_proj * world_p;
    return out;
}
