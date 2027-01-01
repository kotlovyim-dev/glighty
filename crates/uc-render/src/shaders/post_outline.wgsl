// Final picture: sky, occlusion, fog, ink outlines, glow and tone mapping.

struct PostUniforms {
    // x: outlines, y: fog, z: ember_accent, w: ssao
    flags: vec4<f32>,
    // x: volumetric_fog, y: contagion_fx, z: contagion_intensity, w: reduced_flash
    flags2: vec4<f32>,
    // x: width, y: height, z: near, w: far
    screen: vec4<f32>,
    // x: time_secs, y: tan(half fov x), z: tan(half fov y), w: reserved
    extra: vec4<f32>,
    // xy: border on the left and top that is not shown, in pixels (Frame Warp)
    guard: vec4<f32>,
    // x: depth of field, y: focus distance
    lens: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> post: PostUniforms;
@group(0) @binding(1)
var lit_tex: texture_2d<f32>;
@group(0) @binding(2)
var normal_mat_tex: texture_2d<f32>;
@group(0) @binding(3)
var depth_tex: texture_depth_2d;
@group(0) @binding(4)
var<uniform> frame: FrameUniforms;
@group(0) @binding(5)
var bloom_tex: texture_2d<f32>;
@group(0) @binding(6)
var bloom_samp: sampler;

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

fn load_clamped_i(px: vec2<i32>) -> vec2<i32> {
    let max_x = i32(post.screen.x) - 1;
    let max_y = i32(post.screen.y) - 1;
    return vec2<i32>(clamp(px.x, 0, max_x), clamp(px.y, 0, max_y));
}

fn uv_to_px(uv: vec2<f32>) -> vec2<i32> {
    let clamped = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    return load_clamped_i(vec2<i32>(
        i32(clamped.x * post.screen.x),
        i32(clamped.y * post.screen.y),
    ));
}

fn view_pos(px: vec2<i32>, z: f32) -> vec3<f32> {
    let ndc = (vec2<f32>(px) + 0.5) / post.screen.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return vec3<f32>(ndc.x * post.extra.y * z, ndc.y * post.extra.z * z, -z);
}

fn tonemap(c: vec3<f32>) -> vec3<f32> {
    // Filmic curve with a short toe, so dark stone keeps its drawing.
    let x = max(c, vec3<f32>(0.0)) * 1.18;
    let film = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    // Scaling by the brightest channel keeps fire orange where a plain curve turns it yellow.
    let m = max(max(x.r, x.g), max(x.b, 0.0001));
    let fm = (m * (2.51 * m + 0.03)) / (m * (2.43 * m + 0.59) + 0.14);
    let hue = x * (min(fm, 1.0) / m);
    return clamp(mix(film, hue, 0.70), vec3<f32>(0.0), vec3<f32>(1.0));
}

const HORIZON: vec3<f32> = vec3<f32>(0.046, 0.055, 0.073);

// Light behind the clouds along the horizon of the city: roofs and the Wall stand out against it.
const DUSK: vec3<f32> = vec3<f32>(0.345, 0.340, 0.328);

fn horizon() -> vec3<f32> {
    return select(HORIZON, DUSK, frame.moon_dir.w > 0.5);
}

// Low heavy ceiling of cloud over the city, no moon to be seen.
fn overcast(dir: vec3<f32>, time: f32) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let p = dir.xz / (up + 0.22);
    let drift = vec2<f32>(time * 0.008, time * 0.003);
    let big = fbm(p * 0.9 + drift + 3.0);
    let small = fbm(p * vec2<f32>(2.9, 2.2) - drift * 1.3 + 9.0);
    let body = smoothstep(0.30, 0.72, big * 0.68 + small * 0.36);
    let base = mix(DUSK, vec3<f32>(0.066, 0.067, 0.070), pow(up, 0.46));
    var col = base * mix(1.18, 0.50, body);
    let rim = body * (1.0 - body) * 4.0;
    col = col + base * rim * 0.28 * smoothstep(0.4, 0.7, small);
    return mix(DUSK, col, smoothstep(-0.02, 0.14, dir.y));
}

const NOON: vec3<f32> = vec3<f32>(0.80, 0.80, 0.79);

// Pale sky of an ordinary day with drawn clouds: flat white tops, grey bellies, an ink contour.
fn day_sky(dir: vec3<f32>, time: f32) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    var col = mix(NOON, vec3<f32>(0.235, 0.262, 0.300), pow(up, 0.50));
    let sun = -frame.moon_dir.xyz;
    let c = max(dot(dir, sun), 0.0);
    col = col + vec3<f32>(0.55, 0.54, 0.50) * pow(c, 22.0);
    // Few large clouds with lumpy tops, and a lot of open sky.
    let p = dir.xz / (up + 0.30) * vec2<f32>(0.62, 0.95) + vec2<f32>(time * 0.006 + 3.7, time * 0.002 + 1.3);
    let lumps = 0.11 * abs(vnoise(p * 4.3) - 0.5) + 0.045 * abs(vnoise(p * 10.0 + 4.0) - 0.5);
    let d = vnoise(p) * 0.68 + vnoise(p * 2.1 + 7.7) * 0.32 - lumps;
    let edge = 0.585;
    let body = smoothstep(edge, edge + 0.010, d);
    // Towards the sun the cloud is white, away from it the belly is grey, drawn in two steps.
    let q = p + normalize(sun.xz + vec2<f32>(0.001, 0.0)) * 0.20;
    let thick = d - (vnoise(q) * 0.68 + vnoise(q * 2.1 + 7.7) * 0.32 - 0.11 * abs(vnoise(q * 4.3) - 0.5));
    let belly = 0.5 * smoothstep(0.02, 0.03, -thick) + 0.5 * smoothstep(0.09, 0.10, -thick);
    let cloud = mix(vec3<f32>(1.20, 1.19, 1.16), vec3<f32>(0.66, 0.67, 0.69), belly * 0.7);
    let open = smoothstep(0.03, 0.16, dir.y);
    col = mix(col, cloud, body * open);
    let press = vnoise(p * 5.0 + 3.0);
    let line = 1.0 - smoothstep(0.001, 0.002 + 0.004 * press, abs(d - edge));
    col = mix(col, vec3<f32>(0.10, 0.10, 0.11), line * open * 0.75 * smoothstep(0.25, 0.6, press));
    return mix(NOON, col, smoothstep(-0.02, 0.10, dir.y));
}

fn sky(dir: vec3<f32>, time: f32) -> vec3<f32> {
    if (frame.moon_dir.w > 0.5) {
        // The dark spreads over the sky from the side of the Rift, its front bruised and torn.
        var far = 0.5;
        if (frame.rift.w > -1.5) {
            let to = normalize(frame.rift.xz - frame.eye_time.xz + vec2<f32>(0.001, 0.0));
            far = 0.5 - 0.5 * dot(dir.xz, to) + 0.22 * (fbm(dir.xz * 3.0 / (abs(dir.y) + 0.3)) - 0.5);
        }
        let day = day_after(far);
        if (day <= 0.001) {
            return overcast(dir, time);
        }
        if (day >= 0.999) {
            return day_sky(dir, time);
        }
        let front = day * (1.0 - day) * 4.0;
        return mix(overcast(dir, time), day_sky(dir, time), day) * (1.0 - 0.45 * front);
    }
    let up = clamp(dir.y, 0.0, 1.0);
    var col = mix(HORIZON, vec3<f32>(0.010, 0.013, 0.022), pow(up, 0.55));
    // The disc hangs lower than the light really comes from, so it can be seen over the roofs.
    let m = -frame.moon_dir.xyz;
    let md = normalize(vec3<f32>(m.x, m.y * 0.82, m.z));
    let c = dot(dir, md);
    let halo = pow(max(c, 0.0), 26.0);
    // Torn clouds sliding over a flat ceiling.
    let p = dir.xz / (up + 0.16);
    let drift = vec2<f32>(time * 0.010, time * 0.004);
    let big = fbm(p * 1.1 + drift + 3.0);
    let small = fbm(p * vec2<f32>(3.6, 2.7) - drift * 1.4 + 9.0);
    let dens = smoothstep(0.40, 0.68, big * 0.72 + small * 0.34) * (1.0 - 0.55 * smoothstep(0.990, 0.999, c));
    let edge = dens * (1.0 - dens) * 4.0;
    let disc = smoothstep(0.99935, 0.99955, c);
    let craters = 0.78 + 0.34 * vnoise((dir.xy - md.xy) * 160.0);
    col = col + vec3<f32>(0.80, 0.90, 1.05) * disc * craters * (1.0 - dens * 0.88);
    col = col + vec3<f32>(0.090, 0.110, 0.145) * halo * (1.0 - dens * 0.35);
    let cloud = mix(vec3<f32>(0.020, 0.023, 0.031), vec3<f32>(0.075, 0.088, 0.112), smoothstep(0.35, 0.75, small));
    col = mix(col, cloud * (0.75 + 1.9 * halo), dens * 0.82 * smoothstep(-0.02, 0.10, dir.y));
    col = col + vec3<f32>(0.060, 0.074, 0.098) * edge * (0.12 + halo) * 0.8;
    return mix(HORIZON, col, smoothstep(-0.03, 0.16, dir.y));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let px = load_clamped_i(vec2<i32>(i32(in.clip_pos.x), i32(in.clip_pos.y)));
    let d_c = textureLoad(depth_tex, px, 0);

    let outlines_on = post.flags.x > 0.5;
    let fog_on = post.flags.y > 0.5;
    let ember_on = post.flags.z > 0.5;
    let ssao_on = post.flags.w > 0.5;
    let vol_fog_on = post.flags2.x > 0.5;
    let contagion_on = post.flags2.y > 0.5 && post.flags2.z > 0.01;
    let reduced_flash = post.flags2.w > 0.5;
    let time = post.extra.x;
    let wave_t = select(time, 0.0, reduced_flash);

    // Slow contagion pulse (1.2 Hz, below the 3 Hz photosensitivity limit), steady with reduced_flash.
    let pulse_wave = 0.5 + 0.5 * sin(time * 1.2 * 6.2831853);
    let pulse = select(0.72 + 0.28 * pulse_wave, 0.85, reduced_flash);
    let c_amt = select(0.0, clamp(post.flags2.z, 0.0, 1.0) * pulse, contagion_on);

    // Measured on the part of the picture that is shown.
    let shown = post.screen.xy - 2.0 * post.guard.xy;
    let center = (in.uv - 0.5) * post.screen.xy / shown;
    let center_delta = vec2<f32>(center.x * 1.15, center.y);
    let center_d = length(center_delta);
    // The middle of the screen stays undistorted and readable.
    let edge_mask = smoothstep(0.24, 0.72, center_d);

    let is_sky = d_c >= 0.9999;
    let lin_d = linearize_depth(d_c);
    let ndc = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let far_p = frame.inv_view_proj * vec4<f32>(ndc, 0.5, 1.0);
    let eye = frame.eye_time.xyz;
    let ray = normalize(far_p.xyz / far_p.w - eye);
    let vp_c = view_pos(px, lin_d);
    let ray_len = select(length(vp_c), 60.0, is_sky);

    // Lit colour, with the contagion warp and colour split at the edges.
    var lit = textureLoad(lit_tex, px, 0);
    if (contagion_on && edge_mask > 0.001) {
        let warp = vec2<f32>(
            sin(in.uv.y * 28.0 + wave_t * 2.1),
            cos(in.uv.x * 24.0 - wave_t * 1.7),
        ) * (0.008 * c_amt * edge_mask);
        let warp_px = uv_to_px(in.uv + warp);
        let split_px = i32(round(edge_mask * c_amt * 3.5));
        lit = vec4<f32>(
            textureLoad(lit_tex, load_clamped_i(warp_px + vec2<i32>(split_px, 0)), 0).r,
            textureLoad(lit_tex, warp_px, 0).g,
            textureLoad(lit_tex, load_clamped_i(warp_px - vec2<i32>(split_px, 0)), 0).b,
            textureLoad(lit_tex, warp_px, 0).a,
        );
    }
    // How much this pixel burns by itself: ink, shadow and fog keep off it.
    let own = clamp(lit.a, 0.0, 1.0);
    var color = lit.rgb;
    if (is_sky) {
        color = color + sky(ray, wave_t) * (1.0 - own);
    }

    let nm_c = textureLoad(normal_mat_tex, px, 0);
    let n_c = nm_c.xyz / max(length(nm_c.xyz), 0.0001);

    if (ssao_on && !is_sky) {
        // Twelve taps on a spiral about half a metre wide.
        let radius_px = clamp(0.55 / (post.extra.z * lin_d) * post.screen.y * 0.5, 4.0, 90.0);
        var occ = 0.0;
        for (var i: i32 = 0; i < 12; i = i + 1) {
            let fi = f32(i) + 0.5;
            let ang = fi * 2.39996;
            let r = sqrt(fi / 12.0) * radius_px;
            let spx = load_clamped_i(px + vec2<i32>(round(vec2<f32>(cos(ang), sin(ang)) * r)));
            let sd = textureLoad(depth_tex, spx, 0);
            if (sd < 0.9999) {
                let v = view_pos(spx, linearize_depth(sd)) - vp_c;
                let d2 = dot(v, v);
                occ = occ + max(dot(n_c, v) / sqrt(d2 + 0.0001) - 0.12, 0.0) / (1.0 + d2 * 3.2);
            }
        }
        let ao = clamp(1.0 - occ / 12.0 * 2.3, 0.22, 1.0);
        color = color * mix(ao, 1.0, own);
    }

    // Brush outlines from breaks in depth and direction. Stone joints are drawn by the surface itself.
    if (outlines_on && !is_sky) {
        let scale = shown.y / 1080.0;
        let world = eye + ray * ray_len;
        let press = vnoise(vec2<f32>(world.x + world.z, world.y) * 2.6);
        let thick = max(scale * mix(1.0, 2.1, press) * clamp(1.5 - lin_d * 0.022, 0.6, 1.25), 1.0);
        let o = i32(round(thick));
        // Contours go on whatever is behind. Drawn on the figure itself they would fill a thin
        // arm with black, so that inner half fades out within a few metres.
        let inner = mix(0.75, 0.0, smoothstep(3.0, 9.0, lin_d));
        var depth_e = 0.0;
        var norm_e = 0.0;
        var ofs = array<vec2<i32>, 4>(vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
        for (var i = 0; i < 4; i = i + 1) {
            let q = load_clamped_i(px + ofs[i] * o);
            let dq = textureLoad(depth_tex, q, 0);
            let zq = linearize_depth(dq);
            // Distance from the plane of this pixel: a long flat street makes no false lines.
            let off = dot(n_c, view_pos(q, zq) - vp_c);
            let nearer = smoothstep(0.0, 0.02, zq - lin_d);
            depth_e = max(depth_e, smoothstep(0.035, 0.085, abs(off) / (0.55 + lin_d * 0.10)) * mix(1.0, inner, nearer));
            let nq = textureLoad(normal_mat_tex, q, 0);
            let lq = max(length(nq.xyz), 0.0001);
            let nd = 1.0 - dot(n_c, nq.xyz / lq);
            norm_e = max(norm_e, smoothstep(0.12, 0.36, nd) * step(0.01, length(nq.xyz)));
            norm_e = max(norm_e, step(0.5, abs(nq.w - nm_c.w)) * 0.55);
        }
        let fade_n = clamp(1.0 - (lin_d - 5.0) / 17.0, 0.0, 1.0);
        let fade_d = clamp(1.0 - (lin_d - 16.0) / 60.0, 0.25, 1.0);
        let edge = max(depth_e * fade_d, norm_e * fade_n * 0.86) * (0.70 + 0.30 * press);
        // Where a surface is nearly black itself, the contour is drawn in pale chalk instead.
        let deep = (1.0 - smoothstep(0.006, 0.026, luma_of(color))) * step(0.5, frame.moon_dir.w) * (1.0 - frame.mood.x);
        let ink = mix(vec3<f32>(0.0015, 0.0018, 0.0028), vec3<f32>(0.034, 0.039, 0.048), deep);
        color = mix(color, ink, clamp(edge, 0.0, 0.96) * (1.0 - own));
    }

    if (fog_on && !is_sky) {
        // Cold ash haze, thicker near the ground. It stays lighter than ink, so figures read against it.
        let mid_y = max(eye.y + ray.y * ray_len * 0.6, 0.0);
        // From high above only the lower air is hazy, so the map of the city stays clear.
        let lofty = smoothstep(25.0, 90.0, eye.y);
        let dens = select(0.026, 0.0085 * mix(1.0, 0.30, lofty), frame.moon_dir.w > 0.5) * (0.45 + 0.75 * exp(-mid_y * 0.30));
        let day = day_at(eye + ray * ray_len) * step(0.5, frame.moon_dir.w);
        let clear_air = 1.0 - exp(-0.0030 * mix(1.0, 0.5, lofty) * max(ray_len - 35.0, 0.0));
        let f = mix(1.0 - exp(-dens * max(ray_len - 4.5, 0.0)), clear_air, day);
        let toward_moon = pow(max(dot(ray, normalize(-frame.moon_dir.xyz)), 0.0), 5.0);
        // Far away the haze turns darker than the sky, so the Wall and the towers stay readable
        // as silhouettes at any distance.
        let far = smoothstep(55.0, 170.0, ray_len);
        let modern = frame.moon_dir.w > 0.5;
        let haze = horizon() * select(0.80 + 0.65 * toward_moon, 0.60, modern) * mix(1.0, select(0.60, 0.88, modern), far);
        let air = mix(haze, NOON * 0.86, day);
        let edge_of_map = smoothstep(380.0, 690.0, ray_len) * select(0.0, 1.0, modern);
        color = mix(color, air, clamp(select(f, f * 0.85, modern), 0.0, mix(0.88, 0.80, far)) * (1.0 - own * 0.75));
        color = mix(color, mix(horizon() * 0.92, NOON * 0.95, day), edge_of_map);
    }

    if (vol_fog_on) {
        // Light caught in the air around every lamp, solved exactly along the view ray.
        let count = min(frame.light_count.x, 8u);
        for (var i: u32 = 0u; i < count; i = i + 1u) {
            let lp = frame.lights[i].pos_radius;
            let lc = frame.lights[i].color_intensity;
            let q = eye - lp.xyz;
            let b = dot(ray, q);
            let c = dot(q, q);
            let closest2 = max(c - b * b, 0.012);
            let win = clamp(1.0 - closest2 / (lp.w * lp.w * 0.45), 0.0, 1.0);
            if (win <= 0.0) {
                continue;
            }
            let s = 1.0 / sqrt(closest2);
            let glow = s * (atan((ray_len + b) * s) - atan(b * s));
            var col = lc.xyz;
            if (!ember_on) {
                col = vec3<f32>(luma_of(col));
            }
            color = color + col * (min(glow, 9.0) * win * win * lc.w * 0.0042);
        }
        // Low mist drifting over the stones.
        if (!is_sky) {
            let gy = eye.y + ray.y * ray_len;
            let gp = eye.xz + ray.xz * ray_len;
            let m = fbm(gp * 0.22 + vec2<f32>(wave_t * 0.035, wave_t * 0.012));
            let low = smoothstep(0.9, 0.0, gy) * smoothstep(0.42, 0.72, m) * smoothstep(5.0, 16.0, ray_len) * (1.0 - smoothstep(60.0, 150.0, ray_len));
            color = mix(color, horizon() * select(1.10, 0.62, frame.moon_dir.w > 0.5), low * 0.42 * (1.0 - own) * (1.0 - frame.mood.x) * select(1.0, 0.0, in_room(vec3<f32>(gp.x, 1.0, gp.y))));
        }
    }

    if (ember_on) {
        color = color + textureSampleLevel(bloom_tex, bloom_samp, in.uv, 0.0).rgb * 0.55;
    }

    // Dark ink creeping in from the border with contagion.
    if (contagion_on) {
        let vig_wave = 0.03 * sin(atan2(center_delta.y, center_delta.x) * 7.0 + wave_t * 0.9);
        let vig = smoothstep(0.28 - c_amt * 0.12 + vig_wave, 0.78 - c_amt * 0.14, center_d);
        let vig_strength = clamp(vig * (0.45 + 0.50 * c_amt), 0.0, 0.94);
        let vig_col = select(vec3<f32>(0.002, 0.002, 0.003), vec3<f32>(0.016, 0.003, 0.001), ember_on);
        color = mix(color, vig_col, vig_strength);
    }

    color = color * (1.0 - 0.34 * smoothstep(0.38, 0.85, center_d));
    let mapped = tonemap(color);
    // Paper grain, kept out of the blacks.
    let grain = (hash21(in.clip_pos.xy - post.guard.xy) - 0.5) * 0.010 * smoothstep(0.0, 0.08, mapped.g);
    return vec4<f32>(clamp(mapped + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
