//! Offscreen renderer used for screenshots, benchmarks and tests.

use std::path::Path;
use std::time::Instant;

use uc_core::{FIXED_DT, Vec3};
use uc_ecs::World;
use uc_ui::{HudMotion, HudState};
use uc_world::{CameraBookmark, WorldSpec};

use crate::animate::ActorAnimator;
use crate::overlay::{LiveInfo, Overlay, OverlayFrame};
use crate::pipeline::{InkEmberPipeline, RenderPassInput};
use crate::screens::OverlayScreen;
use crate::warp::{Pose, WarpAim};
use crate::{
    BenchEntry, PostEffectsState, QualityPreset, RenderError, RenderFlags, RenderMesh,
    RenderMetrics, SceneMood, mesh_asset_to_render_mesh,
};

/// Offscreen headless `wgpu` renderer (works on hardware GPUs and Lavapipe CPU Vulkan).
pub struct HeadlessRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: InkEmberPipeline,
    /// Created on first use, so captures without a HUD never touch the fonts.
    overlay: Option<Overlay>,
    output_tex: wgpu::Texture,
    output_view: wgpu::TextureView,
    width: u32,
    height: u32,
    adapter_name: String,
    backend: String,
    software_rendering: bool,
    /// Shown by the overlay as if a window were running.
    pub live: LiveInfo,
}

impl HeadlessRenderer {
    pub fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        pollster::block_on(Self::new_async(width, height))
    }

    async fn new_async(width: u32, height: u32) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL,
            ..Default::default()
        });

        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
        {
            Some(a) => a,
            None => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: true,
                })
                .await
                .ok_or(RenderError::NoAdapter)?,
        };

        let info = adapter.get_info();
        let software_rendering = info.device_type == wgpu::DeviceType::Cpu;
        let adapter_name = info.name.clone();
        let backend = format!("{:?}", info.backend);

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("uniquecore_headless_device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await?;

        let target_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let output_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless_output"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let output_view = output_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pipeline = InkEmberPipeline::new(&device, target_format, width, height);
        for (name, asset) in uc_anim::ProceduralMeshLibrary::builtin() {
            pipeline.register_mesh(&device, &name, &mesh_asset_to_render_mesh(&asset));
        }

        Ok(Self {
            device,
            queue,
            pipeline,
            overlay: None,
            output_tex,
            output_view,
            width,
            height,
            adapter_name,
            backend,
            software_rendering,
            live: LiveInfo::default(),
        })
    }

    /// Registers or replaces a multi-part GPU mesh referenced by [`uc_ecs::MeshAssetRef`].
    pub fn register_mesh(&mut self, name: &str, mesh: &RenderMesh) {
        self.pipeline.register_mesh(&self.device, name, mesh);
    }

    /// Converts and registers a `uc_anim::MeshAsset` for GPU rendering.
    pub fn register_mesh_asset(&mut self, asset: &uc_anim::MeshAsset) {
        self.pipeline
            .register_mesh(&self.device, &asset.name, &mesh_asset_to_render_mesh(asset));
    }

    /// Generates the visual-only decoration for a level.
    pub fn load_scenery(&mut self, spec: &WorldSpec) {
        self.pipeline.load_scenery(&self.device, spec);
    }

    /// Registers all builtin procedural Style A meshes from `uc-anim`.
    pub fn load_builtin_meshes(&mut self) {
        for (name, asset) in uc_anim::ProceduralMeshLibrary::builtin() {
            self.pipeline
                .register_mesh(&self.device, &name, &mesh_asset_to_render_mesh(&asset));
        }
    }

    pub fn render_to_png(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        out_path: &Path,
    ) -> Result<RenderMetrics, RenderError> {
        self.render_to_png_with_state(
            world,
            camera,
            flags,
            PostEffectsState::default(),
            None,
            out_path,
        )
    }

    pub fn render_to_png_with_state(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        post_fx: PostEffectsState,
        hud_state: Option<&HudState>,
        out_path: &Path,
    ) -> Result<RenderMetrics, RenderError> {
        let hud = hud_state.cloned().unwrap_or_default();
        self.render_screen_to_png(
            world,
            camera,
            flags,
            post_fx,
            &hud,
            &OverlayScreen::Playing,
            out_path,
        )
    }

    /// Renders one frame with the given overlay screen (start, pause or the game itself).
    /// Fades and entrances in the overlay are shown finished.
    #[allow(clippy::too_many_arguments)]
    pub fn render_screen_to_png(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        post_fx: PostEffectsState,
        hud: &HudState,
        screen: &OverlayScreen,
        out_path: &Path,
    ) -> Result<RenderMetrics, RenderError> {
        let (metrics, rgba) =
            self.render_frame_internal(world, camera, flags, post_fx, hud, screen, true)?;
        let rgba = rgba.unwrap_or_default();

        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::File::create(out_path)?;
        let mut enc = png::Encoder::new(file, self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&rgba)?;

        Ok(metrics)
    }

    /// The finished 3D picture without any overlay, as RGBA rows.
    pub fn render_rgba(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        post_fx: PostEffectsState,
    ) -> Result<Vec<u8>, RenderError> {
        self.pipeline.set_frame_warp(&self.device, None);
        let flags = RenderFlags { hud: false, ..flags };
        let (hud, screen) = (HudState::default(), OverlayScreen::Playing);
        let (_, rgba) =
            self.render_frame_internal(world, camera, flags, post_fx, &hud, &screen, true)?;
        Ok(rgba.unwrap_or_default())
    }

    /// Draws from one camera and shows the picture from others, the way Frame Warp does.
    /// The pictures can be compared with [`HeadlessRenderer::render_rgba`] from those cameras.
    #[allow(clippy::too_many_arguments)]
    pub fn render_warped(
        &mut self,
        world: &World,
        drawn: &CameraBookmark,
        shown: &[CameraBookmark],
        flags: RenderFlags,
        post_fx: PostEffectsState,
        guard: f32,
        use_depth: bool,
    ) -> Result<Vec<Vec<u8>>, RenderError> {
        self.draw_for_warp(world, drawn, flags, post_fx, Some(guard));
        let mut pictures = Vec::new();
        for camera in shown {
            self.submit_warp(1, &warp_aim(world, drawn, camera, use_depth));
            let (buf, padded) = {
                let mut encoder = self.device.create_command_encoder(&Default::default());
                let copy = self.copy_output(&mut encoder);
                self.queue.submit(Some(encoder.finish()));
                copy
            };
            pictures.push(self.read_rows(&buf, padded)?);
        }
        Ok(pictures)
    }

    /// Milliseconds on the graphics card for: one full frame with Frame Warp off, the drawing part
    /// with Frame Warp on, and the warp itself, each the best of several rounds. The last number is
    /// how long a warp takes that was submitted while eight scenes were still being drawn.
    pub fn time_warp(
        &mut self,
        world: &World,
        drawn: &CameraBookmark,
        shown: &CameraBookmark,
        flags: RenderFlags,
        guard: f32,
    ) -> [f64; 4] {
        const ROUNDS: usize = 24;
        const WARPS: u32 = 40;
        let post_fx = PostEffectsState::default();
        let mut best = [f64::MAX; 4];
        let aim = warp_aim(world, drawn, shown, true);
        // Warps come first each time, so the card has left its idle clock for the other two.
        for _ in 0..ROUNDS {
            self.draw_for_warp(world, drawn, flags, post_fx, Some(guard));
            let start = Instant::now();
            self.submit_warp(WARPS, &aim);
            self.device.poll(wgpu::Maintain::Wait);
            let each = start.elapsed().as_secs_f64() * 1000.0 / f64::from(WARPS);
            best[2] = best[2].min(each);
            best[1] = best[1].min(self.draw_for_warp(world, drawn, flags, post_fx, Some(guard)));
        }
        for _ in 0..ROUNDS {
            for _ in 0..3 {
                best[0] = best[0].min(self.draw_for_warp(world, drawn, flags, post_fx, None));
            }
        }
        for _ in 0..3 {
            for _ in 0..8 {
                let commands = self.record_for_warp(world, drawn, flags, post_fx, Some(guard));
                self.queue.submit(Some(commands));
            }
            let start = Instant::now();
            self.submit_warp(1, &aim);
            self.device.poll(wgpu::Maintain::Wait);
            best[3] = best[3].min(start.elapsed().as_secs_f64() * 1000.0);
        }
        best
    }

    /// One scene, for the warp or, without a guard, finished straight into the output. Returns the
    /// milliseconds from submitting to the end of the work.
    fn draw_for_warp(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        post_fx: PostEffectsState,
        guard: Option<f32>,
    ) -> f64 {
        let commands = self.record_for_warp(world, camera, flags, post_fx, guard);
        let start = Instant::now();
        self.queue.submit(Some(commands));
        self.device.poll(wgpu::Maintain::Wait);
        start.elapsed().as_secs_f64() * 1000.0
    }

    fn record_for_warp(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        post_fx: PostEffectsState,
        guard: Option<f32>,
    ) -> wgpu::CommandBuffer {
        self.pipeline.set_frame_warp(&self.device, guard);
        let mut animator = ActorAnimator::default();
        animator.set_view(camera.eye, camera.target, camera.fov_y_deg, self.width as f32 / self.height as f32);
        animator.update(world, post_fx.time_secs);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let input = RenderPassInput {
            output_view: guard.is_none().then_some(&self.output_view),
            world,
            eye: camera.eye,
            target: camera.target,
            up: Vec3::Y,
            fov_y_deg: camera.fov_y_deg,
            flags,
            post_fx,
            hud_quads: &[],
            poses: animator.poses(),
        };
        self.pipeline.encode_world(&self.device, &self.queue, &mut encoder, input);
        encoder.finish()
    }

    fn submit_warp(&self, times: u32, aim: &WarpAim) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for _ in 0..times {
            self.pipeline.encode_warp(&mut encoder, &self.output_view);
        }
        self.pipeline.aim_warp(&self.queue, aim);
        self.queue.submit(Some(encoder.finish()));
    }

    /// Characters the overlay needed so far that no system font could draw.
    pub fn missing_overlay_glyphs(&self) -> String {
        self.overlay
            .as_ref()
            .map(Overlay::missing_chars)
            .unwrap_or_default()
    }

    /// Runs 8 A/B render configurations with full GPU submit + readback sync and no PNG disk I/O.
    pub fn render_bench_matrix(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        contagion: f32,
    ) -> Result<Vec<BenchEntry>, RenderError> {
        let base = RenderFlags::default();
        let configs = [
            (
                "high_all_on",
                QualityPreset::High.to_flags(),
                PostEffectsState::default(),
            ),
            (
                "no_volumetric",
                RenderFlags {
                    volumetric_fog: false,
                    ..base
                },
                PostEffectsState::default(),
            ),
            (
                "no_ssao",
                RenderFlags {
                    ssao: false,
                    ..base
                },
                PostEffectsState::default(),
            ),
            (
                "no_outlines",
                RenderFlags {
                    outlines: false,
                    ..base
                },
                PostEffectsState::default(),
            ),
            (
                "medium_preset",
                QualityPreset::Medium.to_flags(),
                PostEffectsState::default(),
            ),
            (
                "low_preset_iris_xe",
                QualityPreset::Low.to_flags(),
                PostEffectsState::default(),
            ),
            (
                "contagion_active",
                base,
                PostEffectsState {
                    contagion_intensity: contagion.clamp(0.0, 1.0),
                    time_secs: 0.5,
                    reduced_flash: false,
                },
            ),
            (
                "bare_baseline",
                RenderFlags {
                    outlines: false,
                    cel_banding: false,
                    fog: false,
                    volumetric_fog: false,
                    ssao: false,
                    ember_accent: false,
                    contagion_fx: false,
                    hud: false,
                    shadows: false,
                    particles: false,
                    antialias: false,
                    frame_warp: false,
                    depth_of_field: false,
                },
                PostEffectsState::default(),
            ),
        ];

        // The first frame also builds character rigs and pipelines, so it is not timed.
        self.render_frame_internal(
            world,
            camera,
            base,
            PostEffectsState::default(),
            &HudState::default(),
            &OverlayScreen::Playing,
            false,
        )?;
        let mut results = Vec::with_capacity(configs.len());
        for (name, flags, post_fx) in configs {
            let (metrics, _) = self.render_frame_internal(
                world,
                camera,
                flags,
                post_fx,
                &HudState::default(),
                &OverlayScreen::Playing,
                false,
            )?;
            results.push(BenchEntry {
                preset_name: name.to_owned(),
                flags,
                metrics,
            });
        }
        Ok(results)
    }

    /// Renders a linear camera-pan sequence (`frame_00.png`..`frame_XX.png`) into `out_dir`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_sequence(
        &mut self,
        world: &World,
        start_cam: &CameraBookmark,
        end_cam: &CameraBookmark,
        frames: u32,
        flags: RenderFlags,
        post_fx: PostEffectsState,
        out_dir: &Path,
    ) -> Result<Vec<RenderMetrics>, RenderError> {
        if frames == 0 {
            return Ok(Vec::new());
        }
        std::fs::create_dir_all(out_dir)?;
        let mut all_metrics = Vec::with_capacity(frames as usize);
        for i in 0..frames {
            let t = if frames <= 1 {
                0.0
            } else {
                (i as f32) / ((frames - 1) as f32)
            };
            let cam = CameraBookmark {
                name: format!("frame_{i:02}"),
                eye: start_cam.eye.lerp(end_cam.eye, t),
                target: start_cam.target.lerp(end_cam.target, t),
                fov_y_deg: start_cam.fov_y_deg + (end_cam.fov_y_deg - start_cam.fov_y_deg) * t,
            };
            let frame_fx = PostEffectsState {
                time_secs: post_fx.time_secs + (i as f32) * FIXED_DT,
                ..post_fx
            };
            let path = out_dir.join(format!("frame_{i:02}.png"));
            let metrics =
                self.render_to_png_with_state(world, &cam, flags, frame_fx, None, &path)?;
            all_metrics.push(metrics);
        }
        Ok(all_metrics)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_frame_internal(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        post_fx: PostEffectsState,
        hud: &HudState,
        screen: &OverlayScreen,
        read_pixels: bool,
    ) -> Result<(RenderMetrics, Option<Vec<u8>>), RenderError> {
        let t_start = Instant::now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("headless_encoder"),
            });
        let mut animator = ActorAnimator::default();
        animator.set_view(camera.eye, camera.target, camera.fov_y_deg, self.width as f32 / self.height as f32);
        animator.update(world, post_fx.time_secs);
        self.pipeline.mood = SceneMood::from(hud);
        let (mut draw_calls, mut triangles) = self.pipeline.encode_world(
            &self.device,
            &self.queue,
            &mut encoder,
            RenderPassInput {
                output_view: Some(&self.output_view),
                world,
                eye: camera.eye,
                target: camera.target,
                up: Vec3::Y,
                fov_y_deg: camera.fov_y_deg,
                flags,
                post_fx,
                hud_quads: &[],
                poses: animator.poses(),
            },
        );
        if flags.hud {
            let overlay = self
                .overlay
                .get_or_insert_with(|| Overlay::new(&self.device, self.output_tex.format()));
            let drawn = overlay.draw(
                &self.device,
                &self.queue,
                &mut encoder,
                &self.output_view,
                [self.width, self.height],
                &OverlayFrame {
                    hud,
                    motion: &HudMotion::settled(hud),
                    screen,
                    notice: None,
                    time_secs: 0.0,
                    reduced_flash: post_fx.reduced_flash,
                    deaths: 1,
                    live: self.live,
                },
            );
            draw_calls += u32::from(drawn.elements > 0);
            triangles += drawn.elements * 2;
        }

        let (readback_buf, padded_bytes_per_row) = self.copy_output(&mut encoder);

        let cpu_encode_ms = t_start.elapsed().as_secs_f64() * 1000.0;
        self.queue.submit(Some(encoder.finish()));

        let pixels = self.read_rows(&readback_buf, padded_bytes_per_row)?;
        let total_frame_ms = t_start.elapsed().as_secs_f64() * 1000.0;
        let rgba = read_pixels.then_some(pixels);

        Ok((
            RenderMetrics {
                adapter_name: self.adapter_name.clone(),
                backend: self.backend.clone(),
                software_rendering: self.software_rendering,
                width: self.width,
                height: self.height,
                draw_calls,
                triangles,
                cpu_encode_ms,
                total_frame_ms,
            },
            rgba,
        ))
    }

    /// Records a copy of the output. Returns the buffer and the length of its rows.
    fn copy_output(&self, encoder: &mut wgpu::CommandEncoder) -> (wgpu::Buffer, u32) {
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = (self.width * 4).div_ceil(align) * align;
        let readback_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback_buf"),
            size: (padded_bytes_per_row as u64) * (self.height as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.output_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        (readback_buf, padded_bytes_per_row)
    }

    /// Waits for the copy and strips the alignment padding from its rows.
    fn read_rows(&self, buf: &wgpu::Buffer, padded: u32) -> Result<Vec<u8>, RenderError> {
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|_| RenderError::BufferMap)?
            .map_err(|_| RenderError::BufferMap)?;
        let row = self.width as usize * 4;
        let pixels = slice
            .get_mapped_range()
            .chunks(padded as usize)
            .flat_map(|r| &r[..row])
            .copied()
            .collect();
        buf.unmap();
        Ok(pixels)
    }
}

fn warp_aim(
    world: &World,
    drawn: &CameraBookmark,
    shown: &CameraBookmark,
    use_depth: bool,
) -> WarpAim {
    let pose = |c: &CameraBookmark| Pose {
        eye: c.eye,
        target: c.target,
        fov_y_deg: c.fov_y_deg,
        roll_deg: 0.0,
    };
    let feet = world
        .primary_player()
        .and_then(|id| world.transforms.get(&id))
        .map_or(drawn.target, |t| t.position);
    WarpAim {
        drawn: pose(drawn),
        newest: pose(shown),
        hero_feet: [feet; 2],
        strength: 1.0,
        use_depth,
    }
}
