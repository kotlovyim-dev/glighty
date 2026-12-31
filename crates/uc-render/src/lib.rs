//! Single-pass MRT Ink & Ember (Style A) `wgpu` renderer with headless offscreen PNG
//! capture (`HeadlessRenderer`) and optional interactive `winit` viewer (`InteractiveApp`).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{FIXED_DT, Mat4, Vec3, Vec4};
use uc_ecs::{InputFrame, PrimitiveMesh, World};
use uc_physics::{SpringCamera, step_player_movement};
use uc_world::{CameraBookmark, WorldSpec, instantiate_world};
use wgpu::util::DeviceExt;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Runtime toggle flags allowing A/B timing and inspection of each visual pass.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderFlags {
    pub outlines: bool,
    pub cel_banding: bool,
    pub fog: bool,
    pub ember_accent: bool,
}

impl Default for RenderFlags {
    fn default() -> Self {
        Self {
            outlines: true,
            cel_banding: true,
            fog: true,
            ember_accent: true,
        }
    }
}

/// Quality tier matching GTX 1660 Ti primary target and Intel Iris Xe low target.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualityPreset {
    Low,
    Medium,
    High,
}

impl QualityPreset {
    pub fn to_flags(self) -> RenderFlags {
        match self {
            QualityPreset::Low => RenderFlags {
                outlines: true,
                cel_banding: true,
                fog: false,
                ember_accent: true,
            },
            QualityPreset::Medium | QualityPreset::High => RenderFlags::default(),
        }
    }
}

/// Structured performance & adapter telemetry written with every headless capture.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RenderMetrics {
    pub adapter_name: String,
    pub backend: String,
    pub software_rendering: bool,
    pub width: u32,
    pub height: u32,
    pub draw_calls: u32,
    pub triangles: u32,
    pub cpu_encode_ms: f64,
    pub total_frame_ms: f64,
}

#[derive(Error, Debug)]
pub enum RenderError {
    #[error("no usable GPU or software Vulkan adapter found")]
    NoAdapter,
    #[error("failed to request wgpu device: {0}")]
    DeviceRequest(#[from] wgpu::RequestDeviceError),
    #[error("failed to create surface: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
    #[error("buffer map failed")]
    BufferMap,
    #[error("PNG encoding error: {0}")]
    Png(#[from] png::EncodingError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("window event loop error: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceData {
    model: [[f32; 4]; 4],
    norm_0: [f32; 4],
    norm_1: [f32; 4],
    norm_2: [f32; 4],
    base_color_ember: [f32; 4],
    mat_meta: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PointLightGpu {
    pos_radius: [f32; 4],
    color_intensity: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    moon_dir: [f32; 4],
    flags: [f32; 4],
    light_count: [u32; 4],
    lights: [PointLightGpu; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    flags: [f32; 4],
    screen: [f32; 4],
}

const CUBE_VERTICES: &[Vertex] = &[
    // +Z (front)
    Vertex { position: [-1.0, -1.0, 1.0], normal: [0.0, 0.0, 1.0] },
    Vertex { position: [1.0, -1.0, 1.0], normal: [0.0, 0.0, 1.0] },
    Vertex { position: [1.0, 1.0, 1.0], normal: [0.0, 0.0, 1.0] },
    Vertex { position: [-1.0, 1.0, 1.0], normal: [0.0, 0.0, 1.0] },
    // -Z (back)
    Vertex { position: [1.0, -1.0, -1.0], normal: [0.0, 0.0, -1.0] },
    Vertex { position: [-1.0, -1.0, -1.0], normal: [0.0, 0.0, -1.0] },
    Vertex { position: [-1.0, 1.0, -1.0], normal: [0.0, 0.0, -1.0] },
    Vertex { position: [1.0, 1.0, -1.0], normal: [0.0, 0.0, -1.0] },
    // +X (right)
    Vertex { position: [1.0, -1.0, 1.0], normal: [1.0, 0.0, 0.0] },
    Vertex { position: [1.0, -1.0, -1.0], normal: [1.0, 0.0, 0.0] },
    Vertex { position: [1.0, 1.0, -1.0], normal: [1.0, 0.0, 0.0] },
    Vertex { position: [1.0, 1.0, 1.0], normal: [1.0, 0.0, 0.0] },
    // -X (left)
    Vertex { position: [-1.0, -1.0, -1.0], normal: [-1.0, 0.0, 0.0] },
    Vertex { position: [-1.0, -1.0, 1.0], normal: [-1.0, 0.0, 0.0] },
    Vertex { position: [-1.0, 1.0, 1.0], normal: [-1.0, 0.0, 0.0] },
    Vertex { position: [-1.0, 1.0, -1.0], normal: [-1.0, 0.0, 0.0] },
    // +Y (top)
    Vertex { position: [-1.0, 1.0, 1.0], normal: [0.0, 1.0, 0.0] },
    Vertex { position: [1.0, 1.0, 1.0], normal: [0.0, 1.0, 0.0] },
    Vertex { position: [1.0, 1.0, -1.0], normal: [0.0, 1.0, 0.0] },
    Vertex { position: [-1.0, 1.0, -1.0], normal: [0.0, 1.0, 0.0] },
    // -Y (bottom)
    Vertex { position: [-1.0, -1.0, -1.0], normal: [0.0, -1.0, 0.0] },
    Vertex { position: [1.0, -1.0, -1.0], normal: [0.0, -1.0, 0.0] },
    Vertex { position: [1.0, -1.0, 1.0], normal: [0.0, -1.0, 0.0] },
    Vertex { position: [-1.0, -1.0, 1.0], normal: [0.0, -1.0, 0.0] },
];

const CUBE_INDICES: &[u16] = &[
    0, 1, 2, 0, 2, 3,
    4, 5, 6, 4, 6, 7,
    8, 9, 10, 8, 10, 11,
    12, 13, 14, 12, 14, 15,
    16, 17, 18, 16, 18, 19,
    20, 21, 22, 20, 22, 23,
];

const NEAR_PLANE: f32 = 0.2;
const FAR_PLANE: f32 = 120.0;

struct MrtTargets {
    width: u32,
    height: u32,
    lit_view: wgpu::TextureView,
    normal_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    post_bind_group: wgpu::BindGroup,
}

struct InkEmberPipeline {
    geom_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    frame_uniform_buf: wgpu::Buffer,
    post_uniform_buf: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    post_bind_group_layout: wgpu::BindGroupLayout,
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    targets: MrtTargets,
}

impl InkEmberPipeline {
    fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let geom_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ink_ember_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ink_ember.wgsl").into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post_outline_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post_outline.wgsl").into()),
        });

        let frame_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post_uniforms"),
            size: std::mem::size_of::<PostUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame_bg"),
            layout: &frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform_buf.as_entire_binding(),
            }],
        });

        let post_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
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
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            sample_type: wgpu::TextureSampleType::Depth,
                        },
                        count: None,
                    },
                ],
            });

        let geom_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("geom_layout"),
            bind_group_layouts: &[&frame_bgl],
            push_constant_ranges: &[],
        });

        let geom_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("geom_pipeline"),
            layout: Some(&geom_layout),
            vertex: wgpu::VertexState {
                module: &geom_shader,
                entry_point: Some("vs_main"),
                buffers: &[
                    wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                offset: 0,
                                shader_location: 0,
                                format: wgpu::VertexFormat::Float32x3,
                            },
                            wgpu::VertexAttribute {
                                offset: 12,
                                shader_location: 1,
                                format: wgpu::VertexFormat::Float32x3,
                            },
                        ],
                    },
                    wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<InstanceData>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &[
                            wgpu::VertexAttribute { offset: 0, shader_location: 2, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 16, shader_location: 3, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 32, shader_location: 4, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 48, shader_location: 5, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 64, shader_location: 6, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 80, shader_location: 7, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 96, shader_location: 8, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 112, shader_location: 9, format: wgpu::VertexFormat::Float32x4 },
                            wgpu::VertexAttribute { offset: 128, shader_location: 10, format: wgpu::VertexFormat::Float32x4 },
                        ],
                    },
                ],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &geom_shader,
                entry_point: Some("fs_main"),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_layout"),
            bind_group_layouts: &[&post_bind_group_layout],
            push_constant_ranges: &[],
        });

        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post_pipeline"),
            layout: Some(&post_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube_vertices"),
            contents: bytemuck::cast_slice(CUBE_VERTICES),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cube_indices"),
            contents: bytemuck::cast_slice(CUBE_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });

        let targets = Self::create_targets(
            device,
            &post_bind_group_layout,
            &post_uniform_buf,
            width.max(1),
            height.max(1),
        );

        Self {
            geom_pipeline,
            post_pipeline,
            frame_uniform_buf,
            post_uniform_buf,
            frame_bind_group,
            post_bind_group_layout,
            vertex_buf,
            index_buf,
            targets,
        }
    }

    fn create_targets(
        device: &wgpu::Device,
        post_bgl: &wgpu::BindGroupLayout,
        post_uniform_buf: &wgpu::Buffer,
        width: u32,
        height: u32,
    ) -> MrtTargets {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let lit_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mrt_lit"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let normal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mrt_normal_mat"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mrt_depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });

        let lit_view = lit_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let normal_view = normal_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let post_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_bg"),
            layout: post_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: post_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&lit_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
            ],
        });

        MrtTargets {
            width,
            height,
            lit_view,
            normal_view,
            depth_view,
            post_bind_group,
        }
    }

    fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.targets.width != w || self.targets.height != h {
            self.targets = Self::create_targets(
                device,
                &self.post_bind_group_layout,
                &self.post_uniform_buf,
                w,
                h,
            );
        }
    }

    fn encode_world(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: RenderPassInput<'_>,
    ) -> (u32, u32) {
        let RenderPassInput {
            output_view,
            world,
            eye,
            target,
            fov_y_deg,
            flags,
        } = input;
        let width = self.targets.width;
        let height = self.targets.height;
        let aspect = (width as f32) / (height as f32).max(1.0);
        let proj = Mat4::perspective_rh(fov_y_deg.to_radians(), aspect, NEAR_PLANE, FAR_PLANE);
        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
        let view_proj = proj * view;

        let mut lights_gpu = [PointLightGpu {
            pos_radius: [0.0; 4],
            color_intensity: [0.0; 4],
        }; 8];
        let mut light_count = 0usize;
        for (eid, light) in &world.lights {
            if light_count >= 8 {
                break;
            }
            if let Some(tf) = world.transforms.get(eid) {
                lights_gpu[light_count] = PointLightGpu {
                    pos_radius: [tf.position.x, tf.position.y, tf.position.z, light.radius],
                    color_intensity: [
                        light.color[0],
                        light.color[1],
                        light.color[2],
                        light.intensity,
                    ],
                };
                light_count += 1;
            }
        }
        // Attach player's brass lantern dynamically if lit.
        if let Some(pid) = world.primary_player()
            && light_count < 8
            && let (Some(tf), Some(p)) = (world.transforms.get(&pid), world.players.get(&pid))
            && p.lantern_lit
        {
            let lp = tf.position + Vec3::new(0.28, 1.05, -0.10);
            lights_gpu[light_count] = PointLightGpu {
                pos_radius: [lp.x, lp.y, lp.z, 9.0],
                color_intensity: [1.0, 0.42, 0.08, 1.65],
            };
            light_count += 1;
        }

        let moon_dir = Vec3::new(-0.42, -0.78, -0.46).normalize();
        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            view: view.to_cols_array_2d(),
            moon_dir: [moon_dir.x, moon_dir.y, moon_dir.z, 0.0],
            flags: [
                if flags.cel_banding { 1.0 } else { 0.0 },
                if flags.ember_accent { 1.0 } else { 0.0 },
                NEAR_PLANE,
                FAR_PLANE,
            ],
            light_count: [light_count as u32, 0, 0, 0],
            lights: lights_gpu,
        };
        queue.write_buffer(&self.frame_uniform_buf, 0, bytemuck::bytes_of(&frame_u));

        let post_u = PostUniforms {
            flags: [
                if flags.outlines { 1.0 } else { 0.0 },
                if flags.fog { 1.0 } else { 0.0 },
                if flags.ember_accent { 1.0 } else { 0.0 },
                0.0,
            ],
            screen: [width as f32, height as f32, NEAR_PLANE, FAR_PLANE],
        };
        queue.write_buffer(&self.post_uniform_buf, 0, bytemuck::bytes_of(&post_u));

        let mut instances = Vec::with_capacity(world.meshes.len());
        for (eid, mesh) in &world.meshes {
            let Some(tf) = world.transforms.get(eid) else {
                continue;
            };
            let style = world.styles.get(eid).copied().unwrap_or_default();
            let (half_extents, is_player) = match *mesh {
                PrimitiveMesh::Box { half_extents } => (half_extents, world.players.contains_key(eid)),
                PrimitiveMesh::Cylinder { radius, half_height } => {
                    (Vec3::new(radius, half_height, radius), false)
                }
            };
            // Player entity origin is at the feet; shift visual box up by scaled half_height.
            let visual_scale = half_extents * tf.scale;
            let visual_pos = if is_player {
                tf.position + Vec3::new(0.0, visual_scale.y, 0.0)
            } else {
                tf.position
            };
            let model = Mat4::from_scale_rotation_translation(visual_scale, tf.rotation, visual_pos);
            let norm_mat = model.inverse().transpose();
            let c0: Vec4 = norm_mat.x_axis;
            let c1: Vec4 = norm_mat.y_axis;
            let c2: Vec4 = norm_mat.z_axis;
            instances.push(InstanceData {
                model: model.to_cols_array_2d(),
                norm_0: [c0.x, c0.y, c0.z, 0.0],
                norm_1: [c1.x, c1.y, c1.z, 0.0],
                norm_2: [c2.x, c2.y, c2.z, 0.0],
                base_color_ember: [
                    style.base_color[0],
                    style.base_color[1],
                    style.base_color[2],
                    style.ember_intensity,
                ],
                mat_meta: [style.material_id as f32, 0.0, 0.0, 0.0],
            });
        }

        let instance_count = instances.len() as u32;
        let instance_buf = if !instances.is_empty() {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            }))
        } else {
            None
        };

        // Pass 1: Single-pass MRT geometry render (lit HDR + view normal/material ID + depth).
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mrt_geom_pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.lit_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.05,
                                g: 0.05,
                                b: 0.06,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.normal_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            if let Some(inst_buf) = &instance_buf {
                rpass.set_pipeline(&self.geom_pipeline);
                rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                rpass.set_vertex_buffer(1, inst_buf.slice(..));
                rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint16);
                rpass.draw_indexed(0..CUBE_INDICES.len() as u32, 0, 0..instance_count);
            }
        }

        // Pass 2: Fullscreen ink outline + fog + selective ember bloom + tonemap.
        {
            let mut post_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ink_post_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: output_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            post_pass.set_pipeline(&self.post_pipeline);
            post_pass.set_bind_group(0, &self.targets.post_bind_group, &[]);
            post_pass.draw(0..3, 0..1);
        }

        let draw_calls = if instance_count > 0 { 2 } else { 1 };
        let triangles = instance_count * 12 + 1;
        (draw_calls, triangles)
    }
}

struct RenderPassInput<'a> {
    output_view: &'a wgpu::TextureView,
    world: &'a World,
    eye: Vec3,
    target: Vec3,
    fov_y_deg: f32,
    flags: RenderFlags,
}

/// Offscreen headless `wgpu` renderer (works on hardware GPUs and Lavapipe CPU Vulkan).
pub struct HeadlessRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: InkEmberPipeline,
    output_tex: wgpu::Texture,
    output_view: wgpu::TextureView,
    width: u32,
    height: u32,
    adapter_name: String,
    backend: String,
    software_rendering: bool,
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
        let pipeline = InkEmberPipeline::new(&device, target_format, width, height);

        Ok(Self {
            device,
            queue,
            pipeline,
            output_tex,
            output_view,
            width,
            height,
            adapter_name,
            backend,
            software_rendering,
        })
    }

    pub fn render_to_png(
        &mut self,
        world: &World,
        camera: &CameraBookmark,
        flags: RenderFlags,
        out_path: &Path,
    ) -> Result<RenderMetrics, RenderError> {
        let t_start = Instant::now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("headless_encoder"),
            });
        let (draw_calls, triangles) = self.pipeline.encode_world(
            &self.device,
            &self.queue,
            &mut encoder,
            RenderPassInput {
                output_view: &self.output_view,
                world,
                eye: camera.eye,
                target: camera.target,
                fov_y_deg: camera.fov_y_deg,
                flags,
            },
        );

        let bytes_per_pixel = 4u32;
        let unpadded_bytes_per_row = self.width * bytes_per_pixel;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;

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

        let cpu_encode_ms = t_start.elapsed().as_secs_f64() * 1000.0;
        self.queue.submit(Some(encoder.finish()));

        let slice = readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|_| RenderError::BufferMap)?
            .map_err(|_| RenderError::BufferMap)?;

        let total_frame_ms = t_start.elapsed().as_secs_f64() * 1000.0;
        let mapped = slice.get_mapped_range();

        // Strip 256-byte row alignment padding before PNG encoding.
        let mut rgba = Vec::with_capacity((unpadded_bytes_per_row * self.height) as usize);
        for row in 0..self.height as usize {
            let start = row * (padded_bytes_per_row as usize);
            let end = start + (unpadded_bytes_per_row as usize);
            rgba.extend_from_slice(&mapped[start..end]);
        }
        drop(mapped);
        readback_buf.unmap();

        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::File::create(out_path)?;
        let mut enc = png::Encoder::new(file, self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&rgba)?;

        Ok(RenderMetrics {
            adapter_name: self.adapter_name.clone(),
            backend: self.backend.clone(),
            software_rendering: self.software_rendering,
            width: self.width,
            height: self.height,
            draw_calls,
            triangles,
            cpu_encode_ms,
            total_frame_ms,
        })
    }
}

/// Interactive desktop viewer running fixed 60 Hz simulation + `wgpu` surface rendering.
/// Controls: WASD move, Shift sprint, Ctrl crouch, Mouse look, L lantern, F1 outlines, F2 fog, F3 cel.
pub fn run_interactive(spec: WorldSpec, _seed: u64) -> Result<(), RenderError> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = InteractiveApp::new(spec);
    event_loop.run_app(&mut app)?;
    if let Some(err) = app.fatal_error {
        return Err(err);
    }
    Ok(())
}

struct GpuWindowState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: InkEmberPipeline,
}

struct InteractiveApp {
    world: World,
    physics: uc_physics::RapierPhysics,
    camera: SpringCamera,
    flags: RenderFlags,
    gpu: Option<GpuWindowState>,
    held_w: bool,
    held_s: bool,
    held_a: bool,
    held_d: bool,
    held_shift: bool,
    held_ctrl: bool,
    pending_look: [f32; 2],
    pending_toggle_lantern: bool,
    accumulator: f32,
    last_frame: Instant,
    fatal_error: Option<RenderError>,
}

impl InteractiveApp {
    fn new(spec: WorldSpec) -> Self {
        let (world, physics, _graph, _journal) = instantiate_world(&spec, uc_core::WorldId(1));
        Self {
            world,
            physics,
            camera: SpringCamera::default(),
            flags: RenderFlags::default(),
            gpu: None,
            held_w: false,
            held_s: false,
            held_a: false,
            held_d: false,
            held_shift: false,
            held_ctrl: false,
            pending_look: [0.0; 2],
            pending_toggle_lantern: false,
            accumulator: 0.0,
            last_frame: Instant::now(),
            fatal_error: None,
        }
    }

    fn init_gpu(&mut self, window: Arc<Window>) -> Result<GpuWindowState, RenderError> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or(RenderError::NoAdapter)?;

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("uniquecore_window_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        let pipeline = InkEmberPipeline::new(&device, format, config.width, config.height);

        Ok(GpuWindowState {
            window,
            surface,
            config,
            device,
            queue,
            pipeline,
        })
    }
}

impl ApplicationHandler for InteractiveApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("UniqueCore — Phase 0 (F1: Outlines | F2: Fog | F3: Cel | L: Lantern)");
        match event_loop.create_window(attrs) {
            Ok(win) => {
                let win = Arc::new(win);
                match self.init_gpu(win) {
                    Ok(state) => self.gpu = Some(state),
                    Err(e) => {
                        self.fatal_error = Some(e);
                        event_loop.exit();
                    }
                }
            }
            Err(_) => {
                event_loop.exit();
            }
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.pending_look[0] -= (delta.0 as f32) * 0.0028;
            self.pending_look[1] -= (delta.1 as f32) * 0.0028;
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(new_size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.config.width = new_size.width.max(1);
                    gpu.config.height = new_size.height.max(1);
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    gpu.pipeline.resize(&gpu.device, gpu.config.width, gpu.config.height);
                }
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        ..
                    },
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                match code {
                    KeyCode::KeyW => self.held_w = pressed,
                    KeyCode::KeyS => self.held_s = pressed,
                    KeyCode::KeyA => self.held_a = pressed,
                    KeyCode::KeyD => self.held_d = pressed,
                    KeyCode::ShiftLeft | KeyCode::ShiftRight => self.held_shift = pressed,
                    KeyCode::ControlLeft | KeyCode::ControlRight => self.held_ctrl = pressed,
                    KeyCode::KeyL if pressed => self.pending_toggle_lantern = true,
                    KeyCode::F1 if pressed => self.flags.outlines = !self.flags.outlines,
                    KeyCode::F2 if pressed => self.flags.fog = !self.flags.fog,
                    KeyCode::F3 if pressed => self.flags.cel_banding = !self.flags.cel_banding,
                    KeyCode::Escape if pressed => event_loop.exit(),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let frame_dt = (now - self.last_frame).as_secs_f32().min(0.1);
                self.last_frame = now;
                self.accumulator += frame_dt;

                while self.accumulator >= FIXED_DT {
                    let input = InputFrame {
                        move_axis: [
                            (self.held_d as i8 - self.held_a as i8) as f32,
                            (self.held_w as i8 - self.held_s as i8) as f32,
                        ],
                        look_delta: self.pending_look,
                        sprint: self.held_shift,
                        crouch: self.held_ctrl,
                        toggle_lantern: self.pending_toggle_lantern,
                    };
                    self.pending_look = [0.0; 2];
                    self.pending_toggle_lantern = false;
                    if let Some(pid) = self.world.primary_player() {
                        step_player_movement(&mut self.world, &mut self.physics, pid, input, FIXED_DT);
                    }
                    self.accumulator -= FIXED_DT;
                }

                let (eye, target) = if let Some(pid) = self.world.primary_player()
                    && let (Some(tf), Some(p)) =
                        (self.world.transforms.get(&pid), self.world.players.get(&pid))
                {
                    self.camera
                        .solve(&self.physics, tf.position, p.yaw, p.pitch, p.crouching, frame_dt)
                } else {
                    (Vec3::new(0.0, 3.0, 6.0), Vec3::ZERO)
                };

                if let Some(gpu) = &self.gpu
                    && let Ok(frame) = gpu.surface.get_current_texture()
                {
                    let view = frame
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor::default());
                    let mut encoder =
                        gpu.device
                            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("window_encoder"),
                            });
                    gpu.pipeline.encode_world(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        RenderPassInput {
                            output_view: &view,
                            world: &self.world,
                            eye,
                            target,
                            fov_y_deg: 65.0,
                            flags: self.flags,
                        },
                    );
                    gpu.queue.submit(Some(encoder.finish()));
                    frame.present();
                    gpu.window.request_redraw();
                }
            }
            _ => {}
        }
    }
}
