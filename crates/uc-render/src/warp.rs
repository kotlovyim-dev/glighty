//! Frame Warp: late reprojection of the finished picture to the newest mouse position.
//!
//! The scene is drawn with the camera angle of the moment the frame began, plus a hidden border.
//! Right before the picture is shown the mouse is read again, and the picture slides to the newer
//! angle, using depth, because the camera circles the hero. The hero stays where they are on the
//! screen: they are cut out, the world behind them is warped, and they are put back on top.
//!
//! Visual only. The simulation takes the same mouse motion later, in its own tick, from
//! [`LateLook`], which hands every count to every reader exactly once.

use std::collections::VecDeque;

use bytemuck::{Pod, Zeroable};
use uc_core::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::pipeline::{
    FAR_PLANE, MrtTargets, RAW_FLOAT, SMOOTH_FLOAT, bind, color_pass, color_target, layout,
    render_texture, sampler_entry, texture_entry, uniform_entry,
};

/// Hidden border on each side, as a part of the picture. It costs about 19 % more pixels and
/// covers a turn of about 2.3 degrees after the frame was begun.
pub(crate) const GUARD: f32 = 0.045;
/// The wider border for frames that are shown for a long time (a low frame limit).
pub(crate) const GUARD_SLOW: f32 = 0.09;
/// Below this frame limit the wide border is used.
const SLOW_FPS: u32 = 45;
/// Contact shadows and contours of the hero end within this many pixels at 1080 lines.
const HERO_MARGIN: f32 = 100.0;
const TILE: u32 = 16;
const MAX_REACH: f32 = 8.0;
/// Things nearer than this are not followed precisely.
const NEAREST: f32 = 0.6;

// ------------------------------------------------------------------------------------------------
// Mouse
// ------------------------------------------------------------------------------------------------

/// Running total of raw mouse counts. Nothing is ever subtracted, so any number of readers can
/// follow it, each with a [`LookMark`], without losing or repeating motion.
///
/// Motion normally arrives as `winit` events through [`LateLook::add`]. [`LateLook::poll_mouse`]
/// looks at packets that are still waiting, counts them at once and passes them on, so `winit`
/// reports them again a moment later. `early` remembers those, and `add` skips them.
#[derive(Clone, Debug, Default)]
pub(crate) struct LateLook {
    total: [f64; 2],
    early: VecDeque<(f64, f64)>,
    /// Polls in a row that found reports still missing.
    overdue: u32,
    /// Something did not add up. From then on only `winit` events count.
    events_only: bool,
}

/// How far one reader has got.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LookMark([f64; 2]);

/// After this many polls with missing reports, reading early is given up.
const MAX_OVERDUE: u32 = 60;

impl LateLook {
    /// A motion event from `winit`. `wanted` is false while the mouse does not steer the camera;
    /// the event is then only ticked off.
    pub(crate) fn add(&mut self, counts: (f64, f64), wanted: bool) {
        if self.early.front() == Some(&counts) {
            self.early.pop_front();
        } else if wanted {
            self.count(counts);
        }
    }

    fn count(&mut self, counts: (f64, f64)) {
        self.total[0] += counts.0;
        self.total[1] += counts.1;
    }

    /// Counts since `mark`, which stays where it is.
    pub(crate) fn peek(&self, mark: &LookMark) -> [f64; 2] {
        [self.total[0] - mark.0[0], self.total[1] - mark.0[1]]
    }

    /// Counts since `mark`, which moves up to now.
    pub(crate) fn take_since(&self, mark: &mut LookMark) -> [f64; 2] {
        let counts = self.peek(mark);
        mark.0 = self.total;
        counts
    }

    /// Reads what the mouse has sent since the event loop last ran. Only call while the game has
    /// the focus and holds the mouse. Without Windows, or after a mismatch, this does nothing and
    /// the motion simply arrives with the next events.
    pub(crate) fn poll_mouse(&mut self) {
        if self.ready_to_poll() {
            #[cfg(windows)]
            raw::waiting_motion(|counts| self.read_early(counts));
        }
    }

    /// `winit` must have reported everything that was read early before more is.
    fn ready_to_poll(&mut self) -> bool {
        if self.events_only {
            return false;
        }
        self.overdue = if self.early.is_empty() { 0 } else { self.overdue + 1 };
        if self.overdue > MAX_OVERDUE {
            eprintln!("[render] late mouse reading switched off: events did not match");
            self.early.clear();
            self.events_only = true;
        }
        self.overdue == 0
    }

    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn read_early(&mut self, counts: (f64, f64)) {
        self.count(counts);
        self.early.push_back(counts);
    }
}

/// Looks through raw input that Windows has already queued for this thread.
///
/// Nothing is registered here: `winit` has asked for raw input while the window has the focus, and
/// that stays as it is. Every packet is handed on to `winit`. Of anything but a mouse only the
/// header is looked at, to learn that it is not a mouse.
#[cfg(windows)]
mod raw {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_HEADER, RID_INPUT,
        RIM_TYPEMOUSE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RIM_INPUT, WM_INPUT,
    };

    /// `usFlags` bit of tablets and remote desktops, which send places instead of motion.
    const MOVE_ABSOLUTE: u16 = 1;
    /// A mouse with 8000 reports a second sends 133 in a frame. What is left over is not lost.
    const MAX_PACKETS: usize = 512;

    pub(super) fn waiting_motion(mut motion: impl FnMut((f64, f64))) {
        for _ in 0..MAX_PACKETS {
            // SAFETY: an all-zero `MSG` is valid, it only holds numbers and handles.
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            // SAFETY: `msg` is writable, and a null window means every window of this thread.
            if unsafe { PeekMessageW(&mut msg, 0, WM_INPUT, WM_INPUT, PM_REMOVE) } == 0 {
                return;
            }
            // The low byte says whether the game was in front when the packet came.
            if msg.wParam & 0xff == RIM_INPUT as usize
                && let Some(counts) = mouse_motion(msg.lParam)
            {
                motion(counts);
            }
            // SAFETY: `msg` came from `PeekMessageW`. `winit` queues events that come while one of
            // its handlers is running and reports them afterwards.
            unsafe { DispatchMessageW(&msg) };
        }
    }

    /// Relative motion, if the packet is from a mouse that moved.
    fn mouse_motion(handle: HRAWINPUT) -> Option<(f64, f64)> {
        const HEADER: u32 = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        const WHOLE: u32 = std::mem::size_of::<RAWINPUT>() as u32;
        // SAFETY: an all-zero header is valid. The call writes at most `size` bytes into it.
        let (header, read) = unsafe {
            let mut header: RAWINPUTHEADER = std::mem::zeroed();
            let mut size = HEADER;
            let to = (&raw mut header).cast();
            let read = GetRawInputData(handle, RID_HEADER, to, &mut size, HEADER);
            (header, read)
        };
        if read != HEADER || header.dwType != RIM_TYPEMOUSE || header.dwSize > WHOLE {
            return None;
        }
        // SAFETY: as above, and `dwSize` was just checked to fit. The mouse part of the union may
        // be read because the header says that it is the one in use.
        let (mouse, read) = unsafe {
            let mut packet: RAWINPUT = std::mem::zeroed();
            let mut size = WHOLE;
            let to = (&raw mut packet).cast();
            let read = GetRawInputData(handle, RID_INPUT, to, &mut size, HEADER);
            (packet.data.mouse, read)
        };
        // An error is `u32::MAX`, which is not the promised size either.
        let moved = mouse.lLastX != 0 || mouse.lLastY != 0;
        (read == header.dwSize && mouse.usFlags & MOVE_ABSOLUTE == 0 && moved)
            .then(|| (f64::from(mouse.lLastX), f64::from(mouse.lLastY)))
    }
}

// ------------------------------------------------------------------------------------------------
// Pacing
// ------------------------------------------------------------------------------------------------

/// `--fps-limit`: draws the scene at most this often. With Frame Warp on, the time in between is
/// filled with warped copies of the last picture at the rate of the monitor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameCap {
    pub(crate) fps: u32,
    next: f64,
}

impl FrameCap {
    pub(crate) fn new(fps: u32) -> Self {
        Self { fps: fps.clamp(10, 1000), next: 0.0 }
    }

    /// Seconds until the next full frame, 0 when it is due. `now` is any steady clock.
    pub(crate) fn wait(&self, now: f64) -> f64 {
        (self.next - now).max(0.0)
    }

    /// Call when a full frame begins.
    pub(crate) fn begin(&mut self, now: f64) {
        let period = 1.0 / f64::from(self.fps);
        // Keeps the beat, but does not race to catch up after a stall.
        self.next = (self.next + period).max(now + period * 0.5);
    }
}

pub(crate) fn guard_for(cap: Option<&FrameCap>) -> f32 {
    if cap.is_some_and(|c| c.fps < SLOW_FPS) { GUARD_SLOW } else { GUARD }
}

// ------------------------------------------------------------------------------------------------
// Cameras
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pose {
    pub(crate) eye: Vec3,
    pub(crate) target: Vec3,
    /// Of the visible picture, without the hidden border.
    pub(crate) fov_y_deg: f32,
    /// Clockwise tilt.
    pub(crate) roll_deg: f32,
}

impl Pose {
    /// Forward, right and up of the picture, the same way `Mat4::look_at_rh` builds them.
    fn axes(&self) -> [Vec3; 3] {
        let [forward, right, up] = self.level_axes();
        let (sin, cos) = self.roll_deg.to_radians().sin_cos();
        [forward, right * cos - up * sin, up * cos + right * sin]
    }

    /// The same without the tilt: `right` lies level.
    fn level_axes(&self) -> [Vec3; 3] {
        let forward = (self.target - self.eye).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        [forward, right, right.cross(forward)]
    }

    fn towards(&self, newer: &Pose, part: f32) -> Pose {
        if part >= 1.0 {
            return *newer;
        }
        let [a, ..] = self.axes();
        let [b, ..] = newer.axes();
        let eye = self.eye.lerp(newer.eye, part);
        Pose {
            eye,
            target: eye + a.lerp(b, part),
            fov_y_deg: self.fov_y_deg,
            roll_deg: self.roll_deg + (newer.roll_deg - self.roll_deg) * part,
        }
    }
}

/// Everything the warp needs to know, gathered at the last moment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WarpAim {
    /// The camera the scene was drawn with.
    pub(crate) drawn: Pose,
    pub(crate) newest: Pose,
    /// Where the hero stands in the drawn picture and now.
    pub(crate) hero_feet: [Vec3; 2],
    /// 0 leaves the picture as it was drawn.
    pub(crate) strength: f32,
    /// False turns the picture without looking at depth: cheap, for the lowest quality.
    pub(crate) use_depth: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct AimGpu {
    ray: [f32; 4],
    ray_x: [f32; 4],
    ray_y: [f32; 4],
    shift: [f32; 4],
    hero: [f32; 4],
    hero_x: [f32; 4],
    hero_y: [f32; 4],
    rect: [f32; 4],
    size: [f32; 4],
    mode: [f32; 4],
}

/// How much of a warp to show when a wall pushes the newest camera in: `drawn` and `newest` are the
/// lengths of the camera arm. A long push would open holes, and the next frame shows it anyway.
pub(crate) fn wall_fade(drawn: f32, newest: f32) -> f32 {
    1.0 - (((drawn - newest).abs() - 0.04) / 0.16).clamp(0.0, 1.0)
}

/// Clip space of the drawn, widened camera, measured from its eye.
fn drawn_clip(drawn: &Pose, output: [f32; 2], guard: [f32; 2]) -> Mat4 {
    let [f, r, u] = drawn.axes();
    let tan_y = (drawn.fov_y_deg.to_radians() * 0.5).tan();
    let tan_x = tan_y * output[0] / output[1];
    let (sx, sy) = (
        output[0] / (output[0] + 2.0 * guard[0]) / tan_x,
        output[1] / (output[1] + 2.0 * guard[1]) / tan_y,
    );
    // z is not needed. w is the distance along the view.
    Mat4::from_cols(
        Vec4::new(r.x * sx, u.x * sy, 0.0, f.x),
        Vec4::new(r.y * sx, u.y * sy, 0.0, f.y),
        Vec4::new(r.z * sx, u.z * sy, 0.0, f.z),
        Vec4::ZERO,
    )
}

/// View rays of the output picture (middle, per unit x, per unit y) with one metre of depth.
fn rays(pose: &Pose, output: [f32; 2]) -> [Vec3; 3] {
    let [f, r, u] = pose.axes();
    let tan_y = (pose.fov_y_deg.to_radians() * 0.5).tan();
    [f, r * tan_y * output[0] / output[1], u * tan_y]
}

/// The largest part of the turn that still finds every output pixel inside the drawn picture.
fn fit(aim: &WarpAim, output: [f32; 2], guard: [f32; 2]) -> f32 {
    let clip = drawn_clip(&aim.drawn, output, guard);
    let inside = |part: f32| {
        let [f, x, y] = rays(&aim.drawn.towards(&aim.newest, part), output);
        (0..8).all(|i| {
            let (sx, sy) = [
                (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (1.0, 0.0),
                (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0),
            ][i];
            let c = clip * (f + x * sx + y * sy).extend(0.0);
            c.w > 0.05 && c.x.abs() <= c.w * 1.0001 && c.y.abs() <= c.w * 1.0001
        })
    };
    if inside(1.0) {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        if inside(mid) { lo = mid } else { hi = mid }
    }
    lo
}

impl AimGpu {
    fn new(aim: &WarpAim, output: [f32; 2], guard: [f32; 2], rect: Option<[u32; 4]>) -> Self {
        let part = aim.strength.clamp(0.0, 1.0).min(fit(aim, output, guard));
        let now = aim.drawn.towards(&aim.newest, part);
        let hero_now = aim.hero_feet[0].lerp(aim.hero_feet[1], part);
        let clip = drawn_clip(&aim.drawn, output, guard);
        let dir = |v: Vec3| clip * v.extend(0.0);
        let [f, x, y] = rays(&now, output);
        let moved = now.eye - aim.drawn.eye;
        let shift = dir(moved);
        let still = part <= 0.0 || (moved == Vec3::ZERO && now.axes() == aim.drawn.axes());

        // The hero stands in an upright plane that turns with the camera.
        let [fa, ra, _] = aim.drawn.level_axes();
        let [fb, rb, _] = now.level_axes();
        let chest = Vec3::Y * 1.0;
        let (ca, cb) = (aim.hero_feet[0] + chest, hero_now + chest);
        let n = Vec3::new(fb.x, 0.0, fb.z).normalize_or(fa);
        let from_eye = cb - now.eye;
        let depth = from_eye.dot(n);
        let column = |d: Vec3| {
            let along = d.dot(n);
            let side = depth * d.dot(rb) - along * from_eye.dot(rb);
            let up = depth * d.y - along * from_eye.y;
            dir((ca - aim.drawn.eye) * along + ra * side + Vec3::Y * up).to_array()
        };

        let size = [output[0] + 2.0 * guard[0], output[1] + 2.0 * guard[1]];
        // How many tiles apart the nearest and the farthest things can move.
        let parallax = (shift.x * size[0]).hypot(shift.y * size[1]) * 0.5 / NEAREST;
        let reach = (parallax / TILE as f32).ceil() + 1.0;
        Self {
            ray: dir(f).to_array(),
            ray_x: dir(x).to_array(),
            ray_y: dir(y).to_array(),
            shift: shift.to_array(),
            hero: column(f),
            hero_x: column(x),
            hero_y: column(y),
            // An empty rectangle that nothing is inside of when there is no hero to put back.
            rect: rect.map_or([1.0, 1.0, 0.0, 0.0], |[x, y, w, h]| {
                [x, y, x + w, y + h].map(|v| v as f32)
            }),
            size: [size[0], size[1], guard[0], guard[1]],
            mode: [
                f32::from(u8::from(still)),
                reach.min(MAX_REACH),
                f32::from(u8::from(aim.use_depth)),
                0.0,
            ],
        }
    }
}

// ------------------------------------------------------------------------------------------------
// Passes
// ------------------------------------------------------------------------------------------------

/// Bind group layouts and buffers of the main pipeline that the picture without the hero is
/// finished with.
pub(crate) struct Shared<'a> {
    pub(crate) post: &'a wgpu::BindGroupLayout,
    pub(crate) vfx_depth: &'a wgpu::BindGroupLayout,
    pub(crate) fxaa: &'a wgpu::BindGroupLayout,
    pub(crate) post_uniforms: &'a wgpu::Buffer,
    pub(crate) frame_uniforms: &'a wgpu::Buffer,
    pub(crate) sampler: &'a wgpu::Sampler,
    pub(crate) format: wgpu::TextureFormat,
}

struct Targets {
    /// The scene before the hero was drawn into it. Colour only exists around the hero.
    world_lit: wgpu::Texture,
    world_normal: wgpu::Texture,
    world_depth: wgpu::Texture,
    world_lit_view: wgpu::TextureView,
    world_ldr: wgpu::TextureView,
    near: wgpu::TextureView,
    tiles: wgpu::TextureView,
    reach: wgpu::TextureView,
    warped: wgpu::TextureView,
    post_bind: wgpu::BindGroup,
    vfx_bind: wgpu::BindGroup,
    near_bind: wgpu::BindGroup,
    tile_bind: wgpu::BindGroup,
    reach_bind: wgpu::BindGroup,
    warp_bind: wgpu::BindGroup,
    fxaa_bind: wgpu::BindGroup,
}

pub(crate) struct FrameWarp {
    near_pipeline: wgpu::RenderPipeline,
    tile_pipeline: wgpu::RenderPipeline,
    reach_pipeline: wgpu::RenderPipeline,
    warp_pipeline: wgpu::RenderPipeline,
    /// Near, tile, reach and warp, in this order.
    layouts: [wgpu::BindGroupLayout; 4],
    prep_buf: wgpu::Buffer,
    aim_buf: wgpu::Buffer,
    guard_part: f32,
    output: [u32; 2],
    guard: [u32; 2],
    rect: Option<[u32; 4]>,
    targets: Option<Targets>,
}

impl FrameWarp {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, guard_part: f32) -> Self {
        let frag = wgpu::ShaderStages::FRAGMENT;
        let depth = wgpu::TextureSampleType::Depth;
        let layouts = [
            layout(
                device,
                "warp_near_bgl",
                &[uniform_entry(0, frag, false), texture_entry(1, depth)],
            ),
            layout(device, "warp_tile_bgl", &[texture_entry(0, RAW_FLOAT)]),
            layout(
                device,
                "warp_reach_bgl",
                &[uniform_entry(0, frag, false), texture_entry(1, RAW_FLOAT)],
            ),
            layout(
                device,
                "warp_bgl",
                &[
                    uniform_entry(0, frag, false),
                    sampler_entry(1, wgpu::SamplerBindingType::Filtering),
                    texture_entry(2, SMOOTH_FLOAT),
                    texture_entry(3, SMOOTH_FLOAT),
                    texture_entry(4, RAW_FLOAT),
                    texture_entry(5, RAW_FLOAT),
                    texture_entry(6, depth),
                    texture_entry(7, depth),
                    uniform_entry(8, frag, false),
                ],
            ),
        ];
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("warp_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/warp.wgsl").into()),
        });
        let pipeline = |entry: &str, bgl: &wgpu::BindGroupLayout, format| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: &[bgl],
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[color_target(format, None)],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let uniform = |label: &str, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        Self {
            near_pipeline: pipeline("fs_near", &layouts[0], wgpu::TextureFormat::R16Float),
            tile_pipeline: pipeline("fs_tile", &layouts[1], wgpu::TextureFormat::Rg16Float),
            reach_pipeline: pipeline("fs_reach", &layouts[2], wgpu::TextureFormat::Rg16Float),
            warp_pipeline: pipeline("fs_warp", &layouts[3], format),
            layouts,
            prep_buf: uniform("warp_prep", &[0; 16]),
            aim_buf: uniform("warp_aim", bytemuck::bytes_of(&AimGpu::zeroed())),
            guard_part,
            output: [0; 2],
            guard: [0; 2],
            rect: None,
            targets: None,
        }
    }

    pub(crate) fn guard_part(&self) -> f32 {
        self.guard_part
    }

    /// Size to draw the scene at, for a window of this size.
    pub(crate) fn drawn_size(guard_part: f32, output: [u32; 2]) -> [u32; 2] {
        output.map(|v| v + 2 * (v as f32 * guard_part).round() as u32)
    }

    /// The wider vertical view angle that puts the visible picture exactly inside the border.
    pub(crate) fn drawn_fov(&self, fov_y_deg: f32) -> f32 {
        let wider = (self.output[1] + 2 * self.guard[1]) as f32 / self.output[1].max(1) as f32;
        2.0 * ((fov_y_deg.to_radians() * 0.5).tan() * wider).atan().to_degrees()
    }

    /// Hidden border on the left and top, in pixels.
    pub(crate) fn guard(&self) -> [f32; 2] {
        self.guard.map(|v| v as f32)
    }

    pub(crate) fn resize(
        &mut self,
        device: &wgpu::Device,
        shared: &Shared<'_>,
        main: &MrtTargets,
        output: [u32; 2],
    ) {
        self.output = output;
        self.guard = output.map(|v| (v as f32 * self.guard_part).round() as u32);
        self.rect = None;
        let (w, h) = (main.width, main.height);
        let hdr = wgpu::TextureFormat::Rgba16Float;
        let world_lit = render_texture(device, "world_lit", w, h, hdr);
        let world_normal = render_texture(device, "world_normal", w, h, hdr);
        let world_depth =
            render_texture(device, "world_depth", w, h, wgpu::TextureFormat::Depth32Float);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let target = |label: &str, w, h, format| view(&render_texture(device, label, w, h, format));
        let world_lit_view = view(&world_lit);
        let world_normal_view = view(&world_normal);
        let world_depth_view = view(&world_depth);
        let world_ldr = target("world_ldr", w, h, shared.format);
        let near = target("warp_near", w, h, wgpu::TextureFormat::R16Float);
        let (tw, th) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let tiles = target("warp_tiles", tw, th, wgpu::TextureFormat::Rg16Float);
        let reach = target("warp_reach", tw, th, wgpu::TextureFormat::Rg16Float);
        let warped = target("warped", output[0], output[1], shared.format);
        let tex = wgpu::BindingResource::TextureView;
        let bilinear = wgpu::BindingResource::Sampler(shared.sampler);
        self.targets = Some(Targets {
            post_bind: bind(
                device,
                "world_post_bg",
                shared.post,
                &[
                    shared.post_uniforms.as_entire_binding(),
                    tex(&world_lit_view),
                    tex(&world_normal_view),
                    tex(&world_depth_view),
                    shared.frame_uniforms.as_entire_binding(),
                    tex(&main.bloom_a),
                    bilinear.clone(),
                ],
            ),
            vfx_bind: bind(device, "world_vfx_bg", shared.vfx_depth, &[tex(&world_depth_view)]),
            near_bind: bind(
                device,
                "warp_near_bg",
                &self.layouts[0],
                &[self.prep_buf.as_entire_binding(), tex(&world_depth_view)],
            ),
            tile_bind: bind(device, "warp_tile_bg", &self.layouts[1], &[tex(&near)]),
            reach_bind: bind(
                device,
                "warp_reach_bg",
                &self.layouts[2],
                &[self.aim_buf.as_entire_binding(), tex(&tiles)],
            ),
            warp_bind: bind(
                device,
                "warp_bg",
                &self.layouts[3],
                &[
                    self.aim_buf.as_entire_binding(),
                    bilinear.clone(),
                    tex(&main.ldr_view),
                    tex(&world_ldr),
                    tex(&near),
                    tex(&reach),
                    tex(&main.depth_view),
                    tex(&world_depth_view),
                    self.prep_buf.as_entire_binding(),
                ],
            ),
            fxaa_bind: bind(device, "warp_fxaa_bg", shared.fxaa, &[
                tex(&warped),
                bilinear,
                tex(&main.depth_view),
                shared.post_uniforms.as_entire_binding(),
            ]),
            world_lit,
            world_normal,
            world_depth,
            world_lit_view,
            world_ldr,
            near,
            tiles,
            reach,
            warped,
        });
    }

    /// Call after everything except the hero has been drawn. Keeps a copy of the scene without
    /// them. `hero` is the box around them, if they are in sight; it is turned into the part of the
    /// picture that needs both versions.
    pub(crate) fn keep_world(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        main: &MrtTargets,
        hero: Option<(Vec3, Vec3)>,
        view_proj: &Mat4,
    ) {
        let size = [main.width, main.height];
        self.rect = hero.and_then(|(lo, hi)| screen_rect(lo, hi, view_proj, size));
        let Some(t) = &self.targets else { return };
        let mut copy = |from: &wgpu::Texture, to: &wgpu::Texture, [x, y, w, h]: [u32; 4]| {
            let part = |texture| wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            };
            let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            encoder.copy_texture_to_texture(part(from), part(to), extent);
        };
        // Depth can only be copied whole.
        copy(&main.depth_tex, &t.world_depth, [0, 0, size[0], size[1]]);
        if let Some(rect) = self.rect {
            copy(&main.lit_tex, &t.world_lit, rect);
            copy(&main.normal_tex, &t.world_normal, rect);
        }
    }

    /// Effects once more, for the scene without the hero. `None` when they are out of sight.
    /// Set the pipeline, group 0 and the sprites, and draw.
    pub(crate) fn world_vfx_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
    ) -> Option<wgpu::RenderPass<'e>> {
        let (t, [x, y, w, h]) = (self.targets.as_ref()?, self.rect?);
        let load = wgpu::LoadOp::Load;
        let mut pass = color_pass(encoder, "world_vfx_pass", &t.world_lit_view, load);
        pass.set_scissor_rect(x, y, w, h);
        pass.set_bind_group(1, &t.vfx_bind, &[]);
        Some(pass)
    }

    /// Inks the scene without the hero and prepares the depth for the warp. Last step of drawing.
    pub(crate) fn finish_world(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        ink: &wgpu::RenderPipeline,
        near_plane: f32,
    ) {
        let Some(t) = &self.targets else { return };
        let load = wgpu::LoadOp::Load;
        if let Some([x, y, w, h]) = self.rect {
            let mut pass = color_pass(encoder, "world_post_pass", &t.world_ldr, load);
            // The outer part only feeds contact shadows; its picture is the same as with the hero.
            pass.set_scissor_rect(x, y, w, h);
            pass.set_pipeline(ink);
            pass.set_bind_group(0, &t.post_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        let contour = (self.output[1] as f32 * 2.0 / 1080.0).round().max(1.0);
        let prep = [near_plane, FAR_PLANE, contour, 0.0];
        queue.write_buffer(&self.prep_buf, 0, bytemuck::bytes_of(&prep));
        for (label, view, pipeline, group) in [
            ("warp_near_pass", &t.near, &self.near_pipeline, &t.near_bind),
            ("warp_tile_pass", &t.tiles, &self.tile_pipeline, &t.tile_bind),
        ] {
            let mut pass = color_pass(encoder, label, view, load);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Records the warp of the last finished picture into `output`. With `smooth` the edges are
    /// smoothed afterwards, so the cut around the hero is smoothed too. Works any number of times
    /// per drawn picture.
    pub(crate) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        smooth: Option<&wgpu::RenderPipeline>,
    ) {
        let Some(t) = &self.targets else { return };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        let warped = if smooth.is_some() { &t.warped } else { output };
        for (label, view, pipeline, group) in [
            ("warp_reach_pass", &t.reach, &self.reach_pipeline, &t.reach_bind),
            ("warp_pass", warped, &self.warp_pipeline, &t.warp_bind),
        ] {
            let mut pass = color_pass(encoder, label, view, clear);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(fxaa) = smooth {
            let mut pass = color_pass(encoder, "warp_fxaa_pass", output, clear);
            pass.set_pipeline(fxaa);
            pass.set_bind_group(0, &t.fxaa_bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Tells the warp where to go. The very last thing before submitting what `encode` recorded.
    pub(crate) fn aim(&self, queue: &wgpu::Queue, aim: &WarpAim) {
        let gpu = AimGpu::new(aim, self.output.map(|v| v as f32), self.guard(), self.rect);
        queue.write_buffer(&self.aim_buf, 0, bytemuck::bytes_of(&gpu));
    }
}

/// Pixels a box can touch, with room for ink and contact shadows: x, y, width, height.
fn screen_rect(lo: Vec3, hi: Vec3, view_proj: &Mat4, size: [u32; 2]) -> Option<[u32; 4]> {
    let full = size.map(|v| v as f32);
    let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
    for i in 0..8 {
        let pick = |bit: usize, lo: f32, hi: f32| if i & bit == 0 { lo } else { hi };
        let p = Vec3::new(pick(1, lo.x, hi.x), pick(2, lo.y, hi.y), pick(4, lo.z, hi.z));
        let c = *view_proj * p.extend(1.0);
        if c.w < 0.05 {
            // Reaches behind the lens: could be anywhere.
            return Some([0, 0, size[0], size[1]]);
        }
        let at = [(c.x / c.w * 0.5 + 0.5) * full[0], (0.5 - c.y / c.w * 0.5) * full[1]];
        for k in 0..2 {
            a[k] = a[k].min(at[k]);
            b[k] = b[k].max(at[k]);
        }
    }
    let margin = HERO_MARGIN * full[1] / 1080.0;
    let lo = [0, 1].map(|k| (a[k] - margin).floor().clamp(0.0, full[k]) as u32);
    let hi = [0, 1].map(|k| (b[k] + margin).ceil().clamp(0.0, full[k]) as u32);
    (hi[0] > lo[0] && hi[1] > lo[1]).then(|| [lo[0], lo[1], hi[0] - lo[0], hi[1] - lo[1]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CameraSubject, CameraView, FollowCamera, Offset};
    use crate::{HeadlessRenderer, PostEffectsState, RenderFlags};
    use uc_core::WorldId;
    use uc_physics::{PhysicsBackend, RapierPhysics};
    use uc_world::{CameraBookmark, WorldSpec, instantiate_world};

    const OUTPUT: [f32; 2] = [1920.0, 1080.0];

    fn border(part: f32) -> [f32; 2] {
        OUTPUT.map(|v| (v * part).round())
    }

    fn look(physics: &RapierPhysics, camera: &mut FollowCamera, yaw: f32, pitch: f32, dt: f32) -> CameraView {
        let feet = Vec3::new(40.0, 0.0, -130.0);
        let subject = CameraSubject { feet, yaw, pitch, crouching: false, offset: Offset::default(), seated: false };
        camera.update(physics, subject, dt)
    }

    fn pose(view: &CameraView) -> Pose {
        Pose {
            eye: view.eye,
            target: view.target,
            fov_y_deg: view.fov_y_deg,
            roll_deg: view.roll_deg,
        }
    }

    /// Two angles of the real follow camera in open space, as an aim.
    fn turned(yaw_deg: f32, pitch_deg: f32) -> WarpAim {
        let physics = RapierPhysics::new();
        let mut camera = FollowCamera::default();
        let (yaw, pitch) = (0.7f32, -0.1f32);
        let drawn = look(&physics, &mut camera, yaw, pitch, 0.01);
        let newest = look(
            &physics,
            &mut camera,
            yaw + yaw_deg.to_radians(),
            pitch + pitch_deg.to_radians(),
            0.0,
        );
        WarpAim {
            drawn: pose(&drawn),
            newest: pose(&newest),
            hero_feet: [Vec3::new(40.0, 0.0, -130.0); 2],
            strength: 1.0,
            use_depth: true,
        }
    }

    /// Where a camera really shows a point, in units of half the visible picture, and how deep.
    fn shown_at(pose: &Pose, p: Vec3) -> ([f32; 2], f32) {
        let proj = Mat4::perspective_rh(
            pose.fov_y_deg.to_radians(),
            OUTPUT[0] / OUTPUT[1],
            0.2,
            FAR_PLANE,
        );
        // Measured from the eye, because positions far from the middle of the map cost precision.
        let view = Mat4::look_at_rh(Vec3::ZERO, pose.target - pose.eye, pose.axes()[2]);
        let c = proj * view * (p - pose.eye).extend(1.0);
        ([c.x / c.w, c.y / c.w], c.w)
    }

    fn sum(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
        std::array::from_fn(|i| a[i] + b[i] * k)
    }

    #[test]
    fn mouse_counts_reach_every_reader_exactly_once() {
        let mut mouse = LateLook::default();
        let (mut tick, mut other) = (LookMark::default(), LookMark::default());
        let (mut used, mut seen, mut sent) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        for i in 0..1000u32 {
            let d = (f64::from(i % 17) - 8.0, f64::from(i % 5) - 1.0);
            sent = [sent[0] + d.0, sent[1] + d.1];
            if i % 3 == 0 {
                // Read early, and reported by winit afterwards.
                mouse.read_early(d);
                mouse.add(d, true);
            } else {
                mouse.add(d, true);
            }
            if i % 7 == 0 {
                let before = mouse.peek(&tick);
                let taken = mouse.take_since(&mut tick);
                assert_eq!(before, taken, "looking must not use anything up");
                used = [used[0] + taken[0], used[1] + taken[1]];
                assert_eq!(mouse.peek(&tick), [0.0; 2]);
            }
            if i % 4 == 0 {
                let taken = mouse.take_since(&mut other);
                seen = [seen[0] + taken[0], seen[1] + taken[1]];
            }
        }
        let rest = mouse.take_since(&mut tick);
        assert_eq!([used[0] + rest[0], used[1] + rest[1]], sent);
        let rest = mouse.take_since(&mut other);
        assert_eq!([seen[0] + rest[0], seen[1] + rest[1]], sent);
    }

    #[test]
    fn reports_of_early_packets_are_only_ticked_off() {
        let mut mouse = LateLook::default();
        let mark = LookMark::default();
        for d in [(3.0, 1.0), (4.0, 0.0), (4.0, 0.0)] {
            mouse.read_early(d);
        }
        assert!(!mouse.ready_to_poll(), "reports are still on their way");
        // The game was paused in between. That must not leave the list out of step.
        mouse.add((3.0, 1.0), false);
        mouse.add((4.0, 0.0), true);
        mouse.add((4.0, 0.0), true);
        mouse.add((9.0, 9.0), false);
        assert_eq!(mouse.peek(&mark), [11.0, 1.0]);
        assert!(mouse.ready_to_poll());
        mouse.add((4.0, 0.0), true);
        assert_eq!(mouse.peek(&mark), [15.0, 1.0]);
    }

    #[test]
    fn missing_reports_switch_early_reading_off() {
        let mut mouse = LateLook::default();
        let mark = LookMark::default();
        mouse.read_early((5.0, 5.0));
        for _ in 0..=MAX_OVERDUE {
            assert!(!mouse.ready_to_poll());
        }
        assert!(mouse.events_only);
        mouse.add((5.0, 5.0), true);
        assert_eq!(mouse.peek(&mark), [10.0, 10.0], "events count normally from here on");
        assert!(!mouse.ready_to_poll());
    }

    #[test]
    fn frame_cap_keeps_its_beat() {
        let mut cap = FrameCap::new(15);
        let (mut now, mut frames) = (0.0, 0);
        while now < 10.0 {
            if cap.wait(now) <= 0.0 {
                cap.begin(now);
                frames += 1;
            }
            now += 1.0 / 144.0;
        }
        assert!((149..=151).contains(&frames), "{frames}");
        // No burst after a long stall.
        cap.begin(now + 5.0);
        assert!(cap.wait(now + 5.0) > 0.03);
    }

    #[test]
    fn rays_of_every_turn_agree_with_a_real_camera() {
        for (yaw, pitch) in [(1.0, 0.0), (0.0, 1.0), (-3.0, 0.0), (0.0, -3.0), (4.0, 2.5)] {
            let aim = turned(yaw, pitch);
            let guard = border(0.3);
            let gpu = AimGpu::new(&aim, OUTPUT, guard, None);
            let [f, r, u] = aim.newest.axes();
            for (side, up, depth) in [(0.0, 0.0, 2.0), (1.5, -0.8, 3.0), (-6.0, 2.0, 9.0), (40.0, 30.0, 90.0)] {
                let p = aim.newest.eye + f * depth + r * side + u * up;
                let (at, z) = shown_at(&aim.newest, p);
                let (truth, _) = shown_at(&aim.drawn, p);
                let ray = sum(sum(gpu.ray, gpu.ray_x, at[0]), gpu.ray_y, at[1]);
                let c = sum(ray, gpu.shift, 1.0 / z);
                for k in 0..2 {
                    let inner = OUTPUT[k] / (OUTPUT[k] + 2.0 * guard[k]);
                    let found = c[k] / c[3] / inner;
                    let pixels = (found - truth[k]).abs() * 0.5 * OUTPUT[k];
                    assert!(pixels < 0.1, "yaw {yaw} pitch {pitch} at {p}: off by {pixels} px");
                }
            }
            // The middle of the hero lands where the drawn picture has it.
            let chest = aim.hero_feet[0] + Vec3::Y * 1.2;
            let (at, _) = shown_at(&aim.newest, chest);
            let (truth, _) = shown_at(&aim.drawn, chest);
            let c = sum(sum(gpu.hero, gpu.hero_x, at[0]), gpu.hero_y, at[1]);
            for k in 0..2 {
                let inner = OUTPUT[k] / (OUTPUT[k] + 2.0 * guard[k]);
                let pixels = (c[k] / c[3] / inner - truth[k]).abs() * 0.5 * OUTPUT[k];
                assert!(pixels < 0.1, "hero off by {pixels} px");
            }
        }
    }

    #[test]
    fn a_turn_never_leaves_the_hidden_border() {
        let degrees = |part: f32, axis: (f32, f32)| {
            20.0 * fit(&turned(20.0 * axis.0, 20.0 * axis.1), OUTPUT, border(part))
        };
        for part in [GUARD, GUARD_SLOW] {
            let (yaw, pitch) = (degrees(part, (1.0, 0.0)), degrees(part, (0.0, 1.0)));
            println!("border {part}: {yaw:.2} degrees of yaw, {pitch:.2} of pitch");
            let least = if part == GUARD { 1.5 } else { 3.0 };
            assert!(yaw > least && pitch > least);
        }
        assert_eq!(fit(&turned(1.0, 1.0), OUTPUT, border(GUARD)), 1.0);
    }

    #[test]
    fn asking_the_camera_changes_nothing_and_walls_stop_the_warp() {
        let mut physics = RapierPhysics::new();
        physics.refresh_queries();
        let mut camera = FollowCamera::default();
        for _ in 0..50 {
            look(&physics, &mut camera, 0.7, -0.1, 0.01);
        }
        let drawn = look(&physics, &mut camera, 0.7, -0.1, 0.01);
        let again = look(&physics, &mut camera.clone(), 0.7, -0.1, 0.0);
        assert_eq!(pose(&drawn), pose(&again));
        assert_eq!(wall_fade(drawn.reach, again.reach), 1.0);

        // A wall right behind the camera appears between the samples.
        let behind = drawn.eye - (drawn.target - drawn.eye).normalize() * -1.0;
        physics.add_static_box(behind, Vec3::splat(0.3));
        physics.refresh_queries();
        let pushed = look(&physics, &mut camera.clone(), 0.7, -0.1, 0.0);
        assert!(pushed.reach < drawn.reach - 0.5);
        assert_eq!(wall_fade(drawn.reach, pushed.reach), 0.0);
    }

    fn worst(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }

    fn mean(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn warped_pictures_match_real_ones() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("level");
        let (world, ..) = instantiate_world(&spec, WorldId(1));
        let hero = world.primary_player().and_then(|id| world.transforms.get(&id)).expect("hero");
        let physics = RapierPhysics::new();
        let view = |yaw: f32, pitch: f32| {
            let subject = CameraSubject {
                feet: hero.position,
                yaw,
                pitch,
                crouching: false,
                offset: Offset::default(),
                seated: false,
            };
            let v = FollowCamera::default().update(&physics, subject, 0.0);
            CameraBookmark { name: String::new(), eye: v.eye, target: v.target, fov_y_deg: v.fov_y_deg }
        };
        let mut renderer = HeadlessRenderer::new(480, 270).expect("renderer");
        renderer.load_scenery(&spec);
        let fx = PostEffectsState { time_secs: 1.0, ..PostEffectsState::default() };
        for antialias in [true, false] {
            let flags = RenderFlags { hud: false, antialias, ..RenderFlags::default() };
            let drawn = view(0.0, -0.1);
            let shown = [drawn.clone(), view(1.0e-6, -0.1), view(0.017, -0.1), view(0.0, -0.083)];
            let plain = renderer.render_rgba(&world, &drawn, flags, fx).expect("frame");
            let warped = renderer
                .render_warped(&world, &drawn, &shown, flags, fx, GUARD, true)
                .expect("warp");
            // Widening the view and cropping it again leaves the picture as it was.
            assert!(mean(&warped[0], &plain) < 0.5, "{}", mean(&warped[0], &plain));
            // The whole search and the cut around the hero, with nothing to do.
            // Edge smoothing may tip over at single pixels, so a handful is allowed.
            let pairs = warped[1].chunks(4).zip(warped[0].chunks(4));
            let changed = pairs.filter(|(a, b)| worst(a, b) > 1).count();
            assert!(changed <= 5, "{changed} pixels changed");
            for i in [2, 3] {
                let truth = renderer.render_rgba(&world, &shown[i], flags, fx).expect("frame");
                let (with, without) = (mean(&warped[i], &truth), mean(&plain, &truth));
                assert!(with * 2.5 < without, "warp {with:.2}, no warp {without:.2}");
            }
        }
    }
}
