//! Overlay canvas and its GPU pass: ink strips, icons and text drawn over the finished frame.

use std::path::Path;

use bytemuck::{Pod, Zeroable};
use uc_core::Locale;
use uc_ui::{HudMotion, HudState, LocaleCatalog};
use wgpu::util::DeviceExt;

use crate::app::FrameReport;
use crate::screens::{self, MenuHit, OverlayScreen};
use crate::text::{ATLAS_SIZE, FontRole, TextEngine};

/// Height the layout is designed for. Everything scales from here with the window.
const DESIGN_HEIGHT: f32 = 1080.0;
/// Narrowest layout that still fits every panel, in design units.
const DESIGN_MIN_WIDTH: f32 = 1540.0;
/// Below this the text would be too small to read, so panels take more of the screen instead.
const MIN_UI_SCALE: f32 = 0.62;

pub(crate) type Rgb = [f32; 3];

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ElementGpu {
    rect: [f32; 4],
    atlas: [f32; 4],
    color: [f32; 4],
    params: [f32; 4],
}

/// Shapes understood by `overlay.wgsl`.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    Solid,
    /// Brushed ink strip with frayed ends of length `fray` and long edges rough by `rough`.
    Ink { fray: f32, rough: f32, seed: f32 },
    RoundBox { radius: f32 },
    RoundOutline { radius: f32, stroke: f32 },
    Eye { open: f32, stroke: f32, crossed: bool },
    Lantern { lit: bool, stroke: f32 },
    Bell { filled: bool, stroke: f32 },
    Vignette { strength: f32 },
    Diamond,
    Scribble { stroke: f32, seed: f32 },
    Paper { torn: f32, seed: f32 },
    FadeRight { solid: f32 },
    Ring { stroke: f32, part: f32 },
    /// `button`: 0 none, 1 left, 2 right.
    Mouse { button: u8, stroke: f32 },
    Check { brush: f32, part: f32 },
    /// Ink strokes that rush outwards at the edges of the picture.
    Rush { strength: f32, time: f32 },
}

/// What only the running window knows about a frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveInfo {
    /// Mouse position in window pixels while the mouse is free.
    pub cursor: Option<[f32; 2]>,
    /// Part of a full sprint, 0 to 1, for the ink strokes at the edges.
    pub rush: f32,
    /// Frame numbers for the debug line.
    pub report: Option<FrameReport>,
}

/// Collects one frame of overlay elements in design units (1080 units tall at 1:1).
pub(crate) struct Canvas<'a> {
    text: &'a mut TextEngine,
    items: Vec<ElementGpu>,
    scale: f32,
    linear_target: bool,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Opacity applied to everything drawn while it is set.
    pub(crate) opacity: f32,
    /// Second opacity on top, for fading a whole group of widgets that set their own.
    pub(crate) master: f32,
}

fn ui_scale(size_px: [u32; 2]) -> f32 {
    (size_px[1] as f32 / DESIGN_HEIGHT)
        .min(size_px[0] as f32 / DESIGN_MIN_WIDTH)
        .max(MIN_UI_SCALE)
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

impl<'a> Canvas<'a> {
    fn new(text: &'a mut TextEngine, size_px: [u32; 2], linear_target: bool) -> Self {
        let scale = ui_scale(size_px);
        Self {
            text,
            items: Vec::with_capacity(512),
            scale,
            linear_target,
            width: size_px[0] as f32 / scale,
            height: size_px[1] as f32 / scale,
            opacity: 1.0,
            master: 1.0,
        }
    }

    fn color(&self, rgb: Rgb, alpha: f32) -> [f32; 4] {
        let [r, g, b] = if self.linear_target { rgb.map(srgb_to_linear) } else { rgb };
        [r, g, b, (alpha * self.opacity * self.master).clamp(0.0, 1.0)]
    }

    pub(crate) fn shape(&mut self, shape: Shape, rect: [f32; 4], rgb: Rgb, alpha: f32) {
        let s = self.scale;
        // Strokes never get thinner than a pixel.
        let px = |v: f32| (v * s).max(1.0);
        let params = match shape {
            Shape::Solid => [0.0; 4],
            Shape::Ink { fray, rough, seed } => [2.0, fray * s, seed, rough * s],
            Shape::RoundBox { radius } => [3.0, radius * s, 0.0, 0.0],
            Shape::RoundOutline { radius, stroke } => [3.0, radius * s, px(stroke), 0.0],
            Shape::Eye { open, stroke, crossed } => [4.0, open, px(stroke), f32::from(crossed)],
            Shape::Lantern { lit, stroke } => [5.0, f32::from(lit), px(stroke), 0.0],
            Shape::Bell { filled, stroke } => [6.0, f32::from(filled), px(stroke), 0.0],
            Shape::Vignette { strength } => [7.0, strength, 0.0, 0.0],
            Shape::Diamond => [8.0, 0.0, 0.0, 0.0],
            Shape::Scribble { stroke, seed } => [9.0, px(stroke), seed, 0.0],
            Shape::Paper { torn, seed } => [10.0, torn * s, seed, 0.0],
            Shape::FadeRight { solid } => [11.0, solid, 0.0, 0.0],
            Shape::Ring { stroke, part } => [12.0, px(stroke), part, 0.0],
            Shape::Mouse { button, stroke } => [13.0, f32::from(button), px(stroke), 0.0],
            Shape::Check { brush, part } => [14.0, px(brush), part, 0.0],
            Shape::Rush { strength, time } => [15.0, strength, time, 0.0],
        };
        let color = self.color(rgb, alpha);
        if color[3] <= 0.0 || rect[2] <= 0.0 || rect[3] <= 0.0 {
            return;
        }
        let x0 = (rect[0] * s).round();
        let y0 = (rect[1] * s).round();
        let x1 = ((rect[0] + rect[2]) * s).round().max(x0 + 1.0);
        let y1 = ((rect[1] + rect[3]) * s).round().max(y0 + 1.0);
        self.items.push(ElementGpu {
            rect: [x0, y0, x1 - x0, y1 - y0],
            atlas: [0.0; 4],
            color,
            params,
        });
    }

    pub(crate) fn measure(&self, role: FontRole, size: f32, text: &str) -> f32 {
        self.text.measure(role, size * self.scale, text) / self.scale
    }

    /// Draws one line whose capital letters are centred on `center_y`. Returns its width.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text(
        &mut self,
        role: FontRole,
        size: f32,
        x: f32,
        center_y: f32,
        rgb: Rgb,
        alpha: f32,
        text: &str,
    ) -> f32 {
        let s = self.scale;
        let color = self.color(rgb, alpha);
        // Blending in linear light makes dark text look thin and light text look heavy.
        let gamma = if rgb[0] + rgb[1] + rgb[2] < 1.2 { 0.72 } else { 1.12 };
        let baseline = center_y + size * 0.35;
        let items = &mut self.items;
        let width = self.text.layout(role, size * s, [x * s, baseline * s], text, |glyph, at| {
            let [ax, ay, w, h] = glyph.atlas.map(|v| v as f32);
            items.push(ElementGpu {
                rect: [at[0], at[1], w, h],
                atlas: [ax, ay, w, h],
                color,
                params: [1.0, gamma, 0.0, 0.0],
            });
        });
        width / s
    }

    pub(crate) fn text_centered(
        &mut self,
        role: FontRole,
        size: f32,
        center: [f32; 2],
        rgb: Rgb,
        alpha: f32,
        text: &str,
    ) -> f32 {
        let width = self.measure(role, size, text);
        self.text(role, size, center[0] - width * 0.5, center[1], rgb, alpha, text)
    }

    pub(crate) fn wrap(&self, role: FontRole, size: f32, max_width: f32, text: &str) -> Vec<String> {
        self.text.wrap(role, size * self.scale, max_width * self.scale, text)
    }

    /// Wraps centred text into lines of similar length, so no single word is left alone at the end.
    pub(crate) fn wrap_balanced(&self, role: FontRole, size: f32, max_width: f32, text: &str) -> Vec<String> {
        let mut lines = self.wrap(role, size, max_width, text);
        let mut width = max_width * 0.95;
        while lines.len() > 1 && width > max_width * 0.4 {
            let tighter = self.wrap(role, size, width, text);
            if tighter.len() > lines.len() {
                break;
            }
            lines = tighter;
            width -= max_width * 0.05;
        }
        lines
    }

    /// Draws wrapped lines from `y` down. Returns the height used.
    pub(crate) fn lines(
        &mut self,
        role: FontRole,
        size: f32,
        line_height: f32,
        origin: [f32; 2],
        rgb: Rgb,
        lines: &[String],
    ) -> f32 {
        for (i, line) in lines.iter().enumerate() {
            let center = origin[1] + (i as f32 + 0.5) * line_height;
            self.text(role, size, origin[0], center, rgb, 1.0, line);
        }
        lines.len() as f32 * line_height
    }

    pub(crate) fn to_px(&self, rect: [f32; 4]) -> [f32; 4] {
        rect.map(|v| v * self.scale)
    }
}

/// Short confirmation that something was switched on or off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Notice {
    pub(crate) key: &'static str,
    pub(crate) on: bool,
    pub(crate) alpha: f32,
}

/// Everything the overlay needs to know about the current frame.
pub(crate) struct OverlayFrame<'a> {
    pub(crate) hud: &'a HudState,
    pub(crate) motion: &'a HudMotion,
    pub(crate) screen: &'a OverlayScreen,
    pub(crate) notice: Option<Notice>,
    pub(crate) time_secs: f32,
    pub(crate) reduced_flash: bool,
    /// How many times the player has died, used to pick a hint.
    pub(crate) deaths: u32,
    pub(crate) live: LiveInfo,
}

/// Result of drawing: clickable areas in window pixels, and the element count for metrics.
pub(crate) struct OverlayDrawn {
    pub(crate) hits: Vec<MenuHit>,
    pub(crate) elements: u32,
}

/// Translations for the overlay, falling back to raw keys when no catalog was found.
pub(crate) struct Translator<'a> {
    pub(crate) catalog: Option<&'a LocaleCatalog>,
    pub(crate) locale: Locale,
}

impl<'a> Translator<'a> {
    pub(crate) fn tr<'k>(&self, key: &'k str) -> &'k str
    where
        'a: 'k,
    {
        self.catalog.map_or(key, |c| c.tr(self.locale, key))
    }
}

pub(crate) struct Overlay {
    text: TextEngine,
    catalog: Option<LocaleCatalog>,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    atlas_tex: wgpu::Texture,
    globals: wgpu::Buffer,
    linear_target: bool,
}

/// Finds the locale folder from the project root, or from the crate when run by cargo.
pub(crate) fn load_catalog() -> Option<LocaleCatalog> {
    let relative = "games/unquenched/locale";
    let from_crate = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(relative);
    match LocaleCatalog::load_from_dir(Path::new(relative))
        .or_else(|_| LocaleCatalog::load_from_dir(&from_crate))
    {
        Ok(catalog) => Some(catalog),
        Err(err) => {
            eprintln!("[ui] {err}; showing raw text keys");
            None
        }
    }
}

impl Overlay {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/overlay.wgsl").into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay_layout"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ElementGpu>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let atlas_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("overlay_glyph_atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay_globals"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas_view = atlas_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay_bg"),
            layout: &bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
            ],
        });
        Self {
            text: TextEngine::from_system(),
            catalog: load_catalog(),
            pipeline,
            bind_group,
            atlas_tex,
            globals,
            linear_target: format.is_srgb(),
        }
    }

    pub(crate) fn tr<'k>(&'k self, locale: Locale, key: &'k str) -> &'k str {
        self.catalog.as_ref().map_or(key, |c| c.tr(locale, key))
    }

    /// Characters the loaded fonts could not draw so far.
    pub(crate) fn missing_chars(&self) -> String {
        self.text.missing_chars().iter().collect()
    }

    /// Lays out the frame and draws it over `view` in its own pass.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size_px: [u32; 2],
        frame: &OverlayFrame<'_>,
    ) -> OverlayDrawn {
        let tr = Translator { catalog: self.catalog.as_ref(), locale: frame.hud.locale };
        let compose = |text: &mut TextEngine| {
            let mut canvas = Canvas::new(text, size_px, self.linear_target);
            let hits = screens::compose(&mut canvas, &tr, frame);
            (canvas.items, hits)
        };
        let (mut items, mut hits) = compose(&mut self.text);
        // A full atlas (after many window sizes) is emptied and the frame laid out once more.
        if self.text.reset_if_overflowed() {
            (items, hits) = compose(&mut self.text);
        }
        let drawn = OverlayDrawn { hits, elements: items.len() as u32 };
        if items.is_empty() {
            return drawn;
        }

        if let Some(pixels) = self.text.take_dirty_pixels() {
            queue.write_texture(
                self.atlas_tex.as_image_copy(),
                pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ATLAS_SIZE),
                    rows_per_image: Some(ATLAS_SIZE),
                },
                self.atlas_tex.size(),
            );
        }
        let globals = [size_px[0] as f32, size_px[1] as f32, 0.0, 0.0];
        queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&globals));
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("overlay_elements"),
            contents: bytemuck::cast_slice(&items),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, instances.slice(..));
        pass.draw(0..6, 0..drawn.elements);
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_scales_with_window_height_and_stays_readable() {
        assert_eq!(ui_scale([1920, 1080]), 1.0);
        assert_eq!(ui_scale([3840, 2160]), 2.0);
        assert_eq!(ui_scale([960, 540]), MIN_UI_SCALE);
        // A narrow window shrinks the layout instead of cutting it off.
        assert!(ui_scale([1200, 1080]) < 1.0);
    }
}
