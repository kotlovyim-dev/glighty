// Quarter-resolution glow, fed only by things that burn.

struct BlurParams {
    // xy: step in uv, z: 1 for the first pass that picks out glowing pixels
    step_pick: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> params: BlurParams;
@group(0) @binding(1)
var src: texture_2d<f32>;
@group(0) @binding(2)
var samp: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    let p = vec2<f32>(f32(i32(idx & 2u) * 2 - 1), 1.0 - f32(i32(idx & 1u) * 4));
    var out: VsOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let st = params.step_pick.xy;
    if (params.step_pick.z > 0.5) {
        var sum = vec3<f32>(0.0);
        for (var y = 0; y < 2; y = y + 1) {
            for (var x = 0; x < 2; x = x + 1) {
                let o = (vec2<f32>(f32(x), f32(y)) * 2.0 - 1.0) * st;
                let c = textureSampleLevel(src, samp, in.uv + o, 0.0);
                sum = sum + min(c.rgb, vec3<f32>(3.0)) * clamp(c.a, 0.0, 1.0);
            }
        }
        return vec4<f32>(sum * 0.25, 1.0);
    }
    var c = textureSampleLevel(src, samp, in.uv, 0.0).rgb * 0.1964;
    c = c + (textureSampleLevel(src, samp, in.uv + st * 1.41, 0.0).rgb + textureSampleLevel(src, samp, in.uv - st * 1.41, 0.0).rgb) * 0.2969;
    c = c + (textureSampleLevel(src, samp, in.uv + st * 3.29, 0.0).rgb + textureSampleLevel(src, samp, in.uv - st * 3.29, 0.0).rgb) * 0.0945;
    c = c + (textureSampleLevel(src, samp, in.uv + st * 5.18, 0.0).rgb + textureSampleLevel(src, samp, in.uv - st * 5.18, 0.0).rgb) * 0.0104;
    return vec4<f32>(c, 1.0);
}
