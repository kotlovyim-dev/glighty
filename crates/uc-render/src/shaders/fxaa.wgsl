// Smooths the stair-steps left on roofs, wires and ink lines.

@group(0) @binding(0)
var src: texture_2d<f32>;
@group(0) @binding(1)
var samp: sampler;
@group(0) @binding(2)
var depth_tex: texture_depth_2d;

struct PostUniforms {
    flags: vec4<f32>,
    flags2: vec4<f32>,
    screen: vec4<f32>,
    extra: vec4<f32>,
    guard: vec4<f32>,
    lens: vec4<f32>,
}
@group(0) @binding(3)
var<uniform> post: PostUniforms;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(idx & 2u) * 2 - 1), 1.0 - f32(i32(idx & 1u) * 4), 0.0, 1.0);
}

fn lum(c: vec3<f32>) -> f32 {
    return sqrt(dot(c, vec3<f32>(0.299, 0.587, 0.114)));
}

fn depth_m(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(depth_tex));
    // The depth may have a border that is not shown (Frame Warp).
    let at = post.guard.xy + uv * (vec2<f32>(size) - 2.0 * post.guard.xy);
    let d = textureLoad(depth_tex, clamp(vec2<i32>(at), vec2<i32>(0), size - 1), 0);
    return post.screen.z * post.screen.w / max(post.screen.w - d * (post.screen.w - post.screen.z), 0.0001);
}

// Radius of the blur in pixels at this distance.
fn blur_px(z: f32) -> f32 {
    // A subject far away is sharp together with everything behind it, as in a real lens. Only
    // things close to the camera go soft then.
    let far = smoothstep(6.0, 13.0, post.lens.y);
    let f = min(post.lens.y, 9.0);
    var off = (f - z) / max(z, 0.3);
    if (z > f) {
        off = (z - f) / z * (1.0 - far);
    }
    off = off * (1.0 - 0.45 * far);
    // A band around the focus stays perfectly sharp, so the subject keeps its ink.
    return clamp((off - 0.22) * 9.0, 0.0, 7.0) * post.lens.x * post.screen.y / 1080.0;
}

fn lens(uv: vec2<f32>, px: vec2<f32>) -> vec4<f32> {
    let z = depth_m(uv);
    let own = blur_px(z);
    var sum = textureSampleLevel(src, samp, uv, 0.0).rgb;
    var total = 1.0;
    let reach = 7.0 * post.lens.x * post.screen.y / 1080.0;
    for (var i = 1; i < 26; i = i + 1) {
        let k = sqrt(f32(i) / 25.0) * reach;
        let a = f32(i) * 2.39996;
        let q = uv + vec2<f32>(cos(a), sin(a)) * k * px;
        let zq = depth_m(q);
        var r = blur_px(zq);
        // Something sharp in front must not bleed into the soft background.
        if (zq > z) {
            r = min(r, own);
        }
        let w = smoothstep(k - 1.0, k + 0.5, r);
        sum = sum + textureSampleLevel(src, samp, q, 0.0).rgb * w;
        total = total + w;
    }
    return vec4<f32>(sum / total, clamp(own, 0.0, 1.0));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(src));
    let uv = pos.xy * px;
    var c = smooth_edges(pos).rgb;
    if (post.lens.x > 0.001) {
        let soft = lens(uv, px);
        c = mix(c, soft.rgb, soft.a);
        let d = length((uv - 0.5) * vec2<f32>(1.1, 1.0));
        c = c * (1.0 - 0.38 * post.lens.x * smoothstep(0.34, 0.74, d));
    }
    return vec4<f32>(c, 1.0);
}

fn smooth_edges(pos: vec4<f32>) -> vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(src));
    let uv = pos.xy * px;
    let m = textureSampleLevel(src, samp, uv, 0.0).rgb;
    let nw = lum(textureSampleLevel(src, samp, uv + vec2<f32>(-0.5, -0.5) * px, 0.0).rgb);
    let ne = lum(textureSampleLevel(src, samp, uv + vec2<f32>(0.5, -0.5) * px, 0.0).rgb);
    let sw = lum(textureSampleLevel(src, samp, uv + vec2<f32>(-0.5, 0.5) * px, 0.0).rgb);
    let se = lum(textureSampleLevel(src, samp, uv + vec2<f32>(0.5, 0.5) * px, 0.0).rgb);
    let lm = lum(m);
    let lo = min(lm, min(min(nw, ne), min(sw, se)));
    let hi = max(lm, max(max(nw, ne), max(sw, se)));
    if (hi - lo < max(0.030, hi * 0.11)) {
        return vec4<f32>(m, 1.0);
    }
    var dir = vec2<f32>(-((nw + ne) - (sw + se)), (nw + sw) - (ne + se));
    let reduce = max((nw + ne + sw + se) * 0.03125, 0.0078);
    let inv = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * inv, vec2<f32>(-8.0), vec2<f32>(8.0)) * px;
    let a = 0.5 * (textureSampleLevel(src, samp, uv + dir * (1.0 / 3.0 - 0.5), 0.0).rgb
        + textureSampleLevel(src, samp, uv + dir * (2.0 / 3.0 - 0.5), 0.0).rgb);
    let b = a * 0.5 + 0.25 * (textureSampleLevel(src, samp, uv - dir * 0.5, 0.0).rgb
        + textureSampleLevel(src, samp, uv + dir * 0.5, 0.0).rgb);
    let lb = lum(b);
    if (lb < lo || lb > hi) {
        return vec4<f32>(a, 1.0);
    }
    return vec4<f32>(b, 1.0);
}
