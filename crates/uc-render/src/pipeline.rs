//! Ink & Ember GPU pipeline: shadows, geometry, effects, glow, ink post-process, smoothing and HUD.

use std::collections::BTreeMap;

use bytemuck::{Pod, Zeroable};
use uc_core::{EntityId, Mat4, Vec3};
use uc_ecs::{PrimitiveMesh, World};
use uc_ui::HudQuad;
use uc_world::{WorldSpec, WorldTheme};
use wgpu::util::DeviceExt;

use crate::animate::ActorPoses;
use crate::scenery::{Emitter, Room, SHAPE_COUNT, Shape, items};
use crate::surfaces::{Surface, entity_surface, facade_seed, is_replaced, is_stand_in, seed_of};
use crate::vfx::{self, FrameView, MAX_LIGHTS, SHADOW_LIGHTS, Sprite};
use crate::warp::{FrameWarp, Shared, WarpAim};
use crate::{PostEffectsState, RenderFlags, RenderMesh, RenderSubmesh, SceneMood};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct InstanceData {
    model: [[f32; 4]; 4],
    norm_0: [f32; 4],
    norm_1: [f32; 4],
    norm_2: [f32; 4],
    base_color_ember: [f32; 4],
    /// x: material id (outline id), y: surface kind, z: seed, w: 1 for unit shapes
    mat_meta: [f32; 4],
}

impl InstanceData {
    fn new(model: Mat4, color_ember: [f32; 4], mat_meta: [f32; 4]) -> Self {
        let norm = if model.determinant().abs() > 1e-9 {
            model.inverse().transpose()
        } else {
            Mat4::IDENTITY
        };
        let col = |v: uc_core::Vec4| [v.x, v.y, v.z, 0.0];
        Self {
            model: model.to_cols_array_2d(),
            norm_0: col(norm.x_axis),
            norm_1: col(norm.y_axis),
            norm_2: col(norm.z_axis),
            base_color_ember: color_ember,
            mat_meta,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PointLightGpu {
    pos_radius: [f32; 4],
    color_intensity: [f32; 4],
}

/// Mirrors `FrameUniforms` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    moon_view_proj: [[f32; 4]; 4],
    eye_time: [f32; 4],
    moon_dir: [f32; 4],
    flags: [f32; 4],
    flags2: [f32; 4],
    light_count: [u32; 4],
    mood: [f32; 4],
    rift: [f32; 4],
    /// Room each lamp hangs in, -1 outside, -2 for the lantern that goes everywhere.
    light_rooms: [[f32; 4]; 2],
    /// Rooms under a roof, nearest first: two corners, and in the fourth numbers x and z of
    /// the middle of the windows.
    rooms: [[f32; 4]; 3 * ROOMS],
    lights: [PointLightGpu; MAX_LIGHTS],
    cube_faces: [[[f32; 4]; 4]; 6 * SHADOW_LIGHTS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PostUniforms {
    /// x: outlines, y: fog, z: ember_accent, w: ssao
    flags: [f32; 4],
    /// x: volumetric_fog, y: contagion_fx, z: contagion_intensity, w: reduced_flash
    flags2: [f32; 4],
    /// x: width, y: height, z: near, w: far
    screen: [f32; 4],
    /// x: time_secs, y: tan(half fov x), z: tan(half fov y), w: reserved
    extra: [f32; 4],
    /// xy: hidden border on the left and top in pixels (Frame Warp)
    guard: [f32; 4],
    /// x: strength of the depth of field, y: focus distance in metres
    lens: [f32; 4],
}

pub(crate) const CUBE_VERTICES: &[Vertex] = &[
    // +Z (front)
    Vertex {
        position: [-1.0, -1.0, 1.0],
        normal: [0.0, 0.0, 1.0],
    },
    Vertex {
        position: [1.0, -1.0, 1.0],
        normal: [0.0, 0.0, 1.0],
    },
    Vertex {
        position: [1.0, 1.0, 1.0],
        normal: [0.0, 0.0, 1.0],
    },
    Vertex {
        position: [-1.0, 1.0, 1.0],
        normal: [0.0, 0.0, 1.0],
    },
    // -Z (back)
    Vertex {
        position: [1.0, -1.0, -1.0],
        normal: [0.0, 0.0, -1.0],
    },
    Vertex {
        position: [-1.0, -1.0, -1.0],
        normal: [0.0, 0.0, -1.0],
    },
    Vertex {
        position: [-1.0, 1.0, -1.0],
        normal: [0.0, 0.0, -1.0],
    },
    Vertex {
        position: [1.0, 1.0, -1.0],
        normal: [0.0, 0.0, -1.0],
    },
    // +X (right)
    Vertex {
        position: [1.0, -1.0, 1.0],
        normal: [1.0, 0.0, 0.0],
    },
    Vertex {
        position: [1.0, -1.0, -1.0],
        normal: [1.0, 0.0, 0.0],
    },
    Vertex {
        position: [1.0, 1.0, -1.0],
        normal: [1.0, 0.0, 0.0],
    },
    Vertex {
        position: [1.0, 1.0, 1.0],
        normal: [1.0, 0.0, 0.0],
    },
    // -X (left)
    Vertex {
        position: [-1.0, -1.0, -1.0],
        normal: [-1.0, 0.0, 0.0],
    },
    Vertex {
        position: [-1.0, -1.0, 1.0],
        normal: [-1.0, 0.0, 0.0],
    },
    Vertex {
        position: [-1.0, 1.0, 1.0],
        normal: [-1.0, 0.0, 0.0],
    },
    Vertex {
        position: [-1.0, 1.0, -1.0],
        normal: [-1.0, 0.0, 0.0],
    },
    // +Y (top)
    Vertex {
        position: [-1.0, 1.0, 1.0],
        normal: [0.0, 1.0, 0.0],
    },
    Vertex {
        position: [1.0, 1.0, 1.0],
        normal: [0.0, 1.0, 0.0],
    },
    Vertex {
        position: [1.0, 1.0, -1.0],
        normal: [0.0, 1.0, 0.0],
    },
    Vertex {
        position: [-1.0, 1.0, -1.0],
        normal: [0.0, 1.0, 0.0],
    },
    // -Y (bottom)
    Vertex {
        position: [-1.0, -1.0, -1.0],
        normal: [0.0, -1.0, 0.0],
    },
    Vertex {
        position: [1.0, -1.0, -1.0],
        normal: [0.0, -1.0, 0.0],
    },
    Vertex {
        position: [1.0, -1.0, 1.0],
        normal: [0.0, -1.0, 0.0],
    },
    Vertex {
        position: [-1.0, -1.0, 1.0],
        normal: [0.0, -1.0, 0.0],
    },
];

pub(crate) const CUBE_INDICES: &[u32] = &[
    0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 8, 9, 10, 8, 10, 11, 12, 13, 14, 12, 14, 15, 16, 17, 18,
    16, 18, 19, 20, 21, 22, 20, 22, 23,
];

/// Upright cylinder spanning -1..1.
fn cylinder_mesh() -> (Vec<Vertex>, Vec<u32>) {
    const SIDES: u32 = 20;
    let (mut v, mut idx) = (Vec::new(), Vec::new());
    let ring = |i: u32| {
        let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
        (a.cos(), a.sin())
    };
    for i in 0..SIDES {
        let ((x0, z0), (x1, z1)) = (ring(i), ring(i + 1));
        let base = v.len() as u32;
        for (x, y, z) in [(x0, -1.0, z0), (x0, 1.0, z0), (x1, 1.0, z1), (x1, -1.0, z1)] {
            v.push(Vertex {
                position: [x, y, z],
                normal: [x, 0.0, z],
            });
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        for y in [1.0f32, -1.0] {
            let base = v.len() as u32;
            for (x, z) in [(0.0, 0.0), (x0, z0), (x1, z1)] {
                v.push(Vertex {
                    position: [x, y, z],
                    normal: [0.0, y, 0.0],
                });
            }
            if y > 0.0 {
                idx.extend_from_slice(&[base, base + 2, base + 1]);
            } else {
                idx.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
    }
    (v, idx)
}

/// Roof prism: base at y = -1, ridge along z at y = 1.
fn gable_mesh() -> (Vec<Vertex>, Vec<u32>) {
    let (mut v, mut idx) = (Vec::new(), Vec::new());
    let mut face = |pts: &[[f32; 3]], n: Vec3| {
        let base = v.len() as u32;
        let n = n.normalize().to_array();
        v.extend(pts.iter().map(|p| Vertex {
            position: *p,
            normal: n,
        }));
        for i in 1..pts.len() as u32 - 1 {
            idx.extend_from_slice(&[base, base + i, base + i + 1]);
        }
    };
    face(
        &[
            [1.0, -1.0, 1.0],
            [1.0, -1.0, -1.0],
            [0.0, 1.0, -1.0],
            [0.0, 1.0, 1.0],
        ],
        Vec3::new(2.0, 1.0, 0.0),
    );
    face(
        &[
            [-1.0, -1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [0.0, 1.0, 1.0],
            [0.0, 1.0, -1.0],
        ],
        Vec3::new(-2.0, 1.0, 0.0),
    );
    face(
        &[[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [0.0, 1.0, 1.0]],
        Vec3::Z,
    );
    face(
        &[[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [0.0, 1.0, -1.0]],
        Vec3::NEG_Z,
    );
    face(
        &[
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, -1.0, 1.0],
            [-1.0, -1.0, 1.0],
        ],
        Vec3::NEG_Y,
    );
    (v, idx)
}

pub(crate) const NEAR_PLANE: f32 = 0.2;
/// Batch and chunk of a piece of scenery, its index, and the corners of the box around it.
type PlacedPiece = ((usize, usize, i32, i32), usize, Vec3, Vec3);
/// People and beasts further away than this are not drawn.
fn size_of(mesh: &PrimitiveMesh) -> Vec3 {
    match *mesh {
        PrimitiveMesh::Box { half_extents } => half_extents,
        PrimitiveMesh::Cylinder {
            radius,
            half_height,
        } => Vec3::new(radius, half_height, radius),
    }
}

/// Rooms the shader knows at a time.
const ROOMS: usize = 12;
const FIGURE_REACH: f32 = 150.0;
/// A figure outside the picture but nearer than this may still throw a visible shadow.
const FIGURE_SHADOW_REACH: f32 = 12.0;
/// Generous room around a figure's position: the tallest monster with its arms out.
const FIGURE_ROOM: Vec3 = Vec3::splat(4.0);
/// Boxes out of sight are still drawn into the shadow maps up to this distance.
const SHADOW_REACH: f32 = 70.0;
pub(crate) const FAR_PLANE: f32 = 700.0;

const MOON_MAP: u32 = 2048;
const CUBE_TILE: u32 = 512;
/// Half width of the area with moon shadows, in metres.
const MOON_HALF: f32 = 23.0;
const MOON_DIR: Vec3 = Vec3::new(-0.60, -0.62, 0.50);
/// High sun of an ordinary day. It falls through windows that look at the square.
const SUN_DIR: Vec3 = Vec3::new(-0.42, -0.80, 0.55);
/// Buildings cast moon shadows as if they were only this tall.
const STUMP: f32 = 7.0;
/// Side of a scenery chunk in metres.
const CHUNK: f32 = 28.0;
/// Pieces up to this half size are drawn up to this distance.
const REACH: [(f32, f32); 4] = [(0.14, 26.0), (0.50, 48.0), (2.2, 95.0), (f32::MAX, 1.0e6)];
/// Above this height the camera is an overview and the upper storeys are cut away.
const CUTAWAY_HEIGHT: f32 = 7.5;
const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Dynamic uniform offsets have to be multiples of this.
const UNIFORM_STEP: u64 = 256;
/// The moon, the lamp faces and, last, the camera for the depth-first pass.
const SHADOW_VIEWS: usize = 2 + 6 * SHADOW_LIGHTS;
const CAMERA_VIEW: usize = SHADOW_VIEWS - 1;

pub(crate) struct GpuMesh {
    pub(crate) vertex_buf: wgpu::Buffer,
    pub(crate) index_buf: wgpu::Buffer,
    pub(crate) index_count: u32,
    pub(crate) submeshes: Vec<RenderSubmesh>,
    /// Box around every submesh in mesh space: middle and half size.
    bounds: Vec<(Vec3, Vec3)>,
    /// Part number of every vertex, for characters that are drawn in one go.
    part_buf: Option<wgpu::Buffer>,
}

/// Pipeline and data for drawing whole characters: see `vs_body` in the shaders.
struct BodyPass<'a> {
    pipeline: &'a wgpu::RenderPipeline,
    /// Where the pipeline expects the part list.
    group: u32,
    data: Option<&'a BodyData>,
}

struct BodyData {
    /// One `u32` per body: index of its first part.
    firsts: wgpu::Buffer,
    parts: wgpu::BindGroup,
}

struct ShapeMesh {
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    index_count: u32,
}

/// The level's decoration, uploaded once.
struct SceneryGpu {
    instances: wgpu::Buffer,
    batches: Vec<SceneryBatch>,
}

/// One kind of piece over the whole level, stored chunk after chunk so that a run of visible
/// chunks is a single draw.
struct SceneryBatch {
    shape: usize,
    layer: Layer,
    /// How far away these pieces are still worth drawing.
    reach: f32,
    chunks: Vec<SceneryChunk>,
}

struct SceneryChunk {
    first: u32,
    count: u32,
    lo: Vec3,
    hi: Vec3,
    zone: u8,
    phase: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// Street level: also casts shadows.
    Base,
    /// Upper storeys and wires: hidden from overview cameras, no shadows.
    Tall,
    /// Fences and painted marks: colour pass only, never depth or shadows.
    Cut,
}

/// Which scenery a pass wants.
struct SceneryView<'a> {
    tall: bool,
    cut: bool,
    /// Eye for the distance limits, or the lamp and its radius.
    from: Vec3,
    /// Seen by a light and not by the eye.
    shadow: bool,
    radius: f32,
    view_proj: &'a Mat4,
}

pub(crate) struct MrtTargets {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) lit_tex: wgpu::Texture,
    pub(crate) normal_tex: wgpu::Texture,
    pub(crate) depth_tex: wgpu::Texture,
    pub(crate) lit_view: wgpu::TextureView,
    pub(crate) normal_view: wgpu::TextureView,
    pub(crate) depth_view: wgpu::TextureView,
    pub(crate) post_bind_group: wgpu::BindGroup,
    vfx_depth_bind_group: wgpu::BindGroup,
    pub(crate) bloom_a: wgpu::TextureView,
    bloom_b: wgpu::TextureView,
    /// Bind groups for: pick glowing pixels, blur across, blur down.
    bloom_steps: [wgpu::BindGroup; 3],
    pub(crate) ldr_view: wgpu::TextureView,
    fxaa_bind_group: wgpu::BindGroup,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct HudQuadGpu {
    rect: [f32; 4],
    color: [f32; 4],
}

struct Layouts {
    post: wgpu::BindGroupLayout,
    vfx_depth: wgpu::BindGroupLayout,
    bloom: wgpu::BindGroupLayout,
    fxaa: wgpu::BindGroupLayout,
    bodies: wgpu::BindGroupLayout,
}

pub(crate) struct InkEmberPipeline {
    geom_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    depth_pipeline: wgpu::RenderPipeline,
    body_geom_pipeline: wgpu::RenderPipeline,
    body_shadow_pipeline: wgpu::RenderPipeline,
    body_depth_pipeline: wgpu::RenderPipeline,
    vfx_pipeline: wgpu::RenderPipeline,
    bloom_pipeline: wgpu::RenderPipeline,
    post_pipeline: wgpu::RenderPipeline,
    fxaa_pipeline: wgpu::RenderPipeline,
    hud_pipeline: wgpu::RenderPipeline,
    frame_uniform_buf: wgpu::Buffer,
    post_uniform_buf: wgpu::Buffer,
    shadow_uniform_buf: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    shadow_view_bind_group: wgpu::BindGroup,
    shadow_map_bind_group: wgpu::BindGroup,
    moon_map_view: wgpu::TextureView,
    cube_map_view: wgpu::TextureView,
    linear_sampler: wgpu::Sampler,
    layouts: Layouts,
    output_format: wgpu::TextureFormat,
    shapes: [ShapeMesh; SHAPE_COUNT],
    scenery: Option<SceneryGpu>,
    theme: WorldTheme,
    drum_fires: Vec<Vec3>,
    cutaway: bool,
    /// Daylight and camera of the moment, set before each frame.
    pub(crate) mood: SceneMood,
    /// The last scene wants the edge smoothing pass, which also holds the depth of field.
    smooth: bool,
    rooms: Vec<Room>,
    emitters: Vec<Emitter>,
    /// For every room, whether it already shows what the attack left. It changes only while
    /// the camera looks elsewhere.
    struck: std::cell::RefCell<Vec<bool>>,
    /// Rooms whose furniture cannot be seen from where the camera is, counted from 1.
    closed: std::cell::RefCell<Vec<bool>>,
    /// The Rift of this level has been seen shut, so its opening is a scene to show.
    rift_clock: std::cell::Cell<vfx::RiftClock>,
    /// Where the siren doors stand while the city is calm.
    calm_gates: Vec<(String, Vec3)>,
    meshes: BTreeMap<String, GpuMesh>,
    pub(crate) targets: MrtTargets,
    warp: Option<FrameWarp>,
    /// Size of the picture that is shown. `targets` are larger while Frame Warp is on.
    output_size: [u32; 2],
}

pub(crate) fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    dynamic: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            multisampled: false,
            view_dimension: wgpu::TextureViewDimension::D2,
            sample_type,
        },
        count: None,
    }
}

pub(crate) fn sampler_entry(
    binding: u32,
    ty: wgpu::SamplerBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

pub(crate) const RAW_FLOAT: wgpu::TextureSampleType =
    wgpu::TextureSampleType::Float { filterable: false };
pub(crate) const SMOOTH_FLOAT: wgpu::TextureSampleType =
    wgpu::TextureSampleType::Float { filterable: true };

pub(crate) fn layout(
    device: &wgpu::Device,
    label: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries,
    })
}

pub(crate) fn bind(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource<'_>],
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry<'_>> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &entries,
    })
}

pub(crate) fn render_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn render_view(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    render_texture(device, label, width, height, format)
        .create_view(&wgpu::TextureViewDescriptor::default())
}

pub(crate) fn color_target(
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format,
        blend,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

/// Pipeline for a pass that draws without a depth attachment.
fn flat_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: String,
    layouts: &[&wgpu::BindGroupLayout],
    buffers: &[wgpu::VertexBufferLayout<'_>],
    target: Option<wgpu::ColorTargetState>,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: layouts,
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[target],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

pub(crate) fn color_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        occlusion_query_set: None,
        timestamp_writes: None,
    })
}

fn depth_state(bias: wgpu::DepthBiasState) -> Option<wgpu::DepthStencilState> {
    Some(wgpu::DepthStencilState {
        format: DEPTH,
        depth_write_enabled: true,
        depth_compare: wgpu::CompareFunction::LessEqual,
        stencil: wgpu::StencilState::default(),
        bias,
    })
}

const COMMON: &str = include_str!("shaders/common.wgsl");

const VERTEX_ATTRS: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
const INSTANCE_ATTRS: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
    2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
    7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4
];
const BODY_ATTRS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![2 => Uint32];
const PART_ATTRS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![3 => Uint32];
const SPRITE_ATTRS: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];

impl InkEmberPipeline {
    pub(crate) fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let uniform_buffer = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame_uniform_buf = uniform_buffer(
            "frame_uniforms",
            std::mem::size_of::<FrameUniforms>() as u64,
        );
        let post_uniform_buf =
            uniform_buffer("post_uniforms", std::mem::size_of::<PostUniforms>() as u64);
        let shadow_uniform_buf = uniform_buffer("shadow_views", UNIFORM_STEP * SHADOW_VIEWS as u64);

        let depth_sample = wgpu::TextureSampleType::Depth;
        let frag = wgpu::ShaderStages::FRAGMENT;
        let frame_bgl = layout(
            device,
            "frame_bgl",
            &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, false)],
        );
        let shadow_map_bgl = layout(
            device,
            "shadow_map_bgl",
            &[
                texture_entry(0, depth_sample),
                texture_entry(1, depth_sample),
                sampler_entry(2, wgpu::SamplerBindingType::Comparison),
            ],
        );
        let shadow_view_bgl = layout(
            device,
            "shadow_view_bgl",
            &[uniform_entry(0, wgpu::ShaderStages::VERTEX, true)],
        );
        let layouts = Layouts {
            post: layout(
                device,
                "post_bgl",
                &[
                    uniform_entry(0, frag, false),
                    texture_entry(1, RAW_FLOAT),
                    texture_entry(2, RAW_FLOAT),
                    texture_entry(3, depth_sample),
                    uniform_entry(4, frag, false),
                    texture_entry(5, SMOOTH_FLOAT),
                    sampler_entry(6, wgpu::SamplerBindingType::Filtering),
                ],
            ),
            vfx_depth: layout(device, "vfx_depth_bgl", &[texture_entry(0, depth_sample)]),
            bloom: layout(
                device,
                "bloom_bgl",
                &[
                    uniform_entry(0, frag, false),
                    texture_entry(1, SMOOTH_FLOAT),
                    sampler_entry(2, wgpu::SamplerBindingType::Filtering),
                ],
            ),
            fxaa: layout(
                device,
                "fxaa_bgl",
                &[
                    texture_entry(0, SMOOTH_FLOAT),
                    sampler_entry(1, wgpu::SamplerBindingType::Filtering),
                    texture_entry(2, depth_sample),
                    uniform_entry(3, frag, false),
                ],
            ),
            bodies: layout(
                device,
                "bodies_bgl",
                &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            ),
        };

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let moon_map_view = render_view(device, "moon_shadow_map", MOON_MAP, MOON_MAP, DEPTH);
        let cube_map_view = render_view(
            device,
            "lamp_shadow_map",
            CUBE_TILE * 6,
            CUBE_TILE * SHADOW_LIGHTS as u32,
            DEPTH,
        );

        let frame_bind_group = bind(
            device,
            "frame_bg",
            &frame_bgl,
            &[frame_uniform_buf.as_entire_binding()],
        );
        let shadow_map_bind_group = bind(
            device,
            "shadow_map_bg",
            &shadow_map_bgl,
            &[
                wgpu::BindingResource::TextureView(&moon_map_view),
                wgpu::BindingResource::TextureView(&cube_map_view),
                wgpu::BindingResource::Sampler(&shadow_sampler),
            ],
        );
        let shadow_view_bind_group = bind(
            device,
            "shadow_view_bg",
            &shadow_view_bgl,
            &[wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &shadow_uniform_buf,
                offset: 0,
                size: wgpu::BufferSize::new(64),
            })],
        );

        let world_buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &VERTEX_ATTRS,
            },
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<InstanceData>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &INSTANCE_ATTRS,
            },
        ];
        let body_buffers = [
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &VERTEX_ATTRS,
            },
            wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &BODY_ATTRS,
            },
            wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &PART_ATTRS,
            },
        ];
        let solid = wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            front_face: wgpu::FrontFace::Ccw,
            ..Default::default()
        };

        let geom_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ink_ember_shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{COMMON}\n{}", include_str!("shaders/ink_ember.wgsl")).into(),
            ),
        });
        let geom_layout = |groups: &[&wgpu::BindGroupLayout]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("geom_layout"),
                bind_group_layouts: groups,
                push_constant_ranges: &[],
            })
        };
        let geometry = |label: &str,
                        layout: wgpu::PipelineLayout,
                        entry: &str,
                        buffers: &[wgpu::VertexBufferLayout<'_>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &geom_shader,
                    entry_point: Some(entry),
                    buffers,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &geom_shader,
                    entry_point: Some("fs_main"),
                    targets: &[color_target(HDR, None), color_target(HDR, None)],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: solid,
                depth_stencil: depth_state(wgpu::DepthBiasState::default()),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let geom_pipeline = geometry(
            "geom_pipeline",
            geom_layout(&[&frame_bgl, &shadow_map_bgl]),
            "vs_main",
            &world_buffers,
        );
        let body_geom_pipeline = geometry(
            "body_geom_pipeline",
            geom_layout(&[&frame_bgl, &shadow_map_bgl, &layouts.bodies]),
            "vs_body",
            &body_buffers,
        );

        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/shadow.wgsl").into()),
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow_layout"),
            bind_group_layouts: &[&shadow_view_bgl],
            push_constant_ranges: &[],
        });
        let body_shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("body_shadow_layout"),
            bind_group_layouts: &[&shadow_view_bgl, &layouts.bodies],
            push_constant_ranges: &[],
        });
        let depth_only = |label: &str, body: bool, bias: wgpu::DepthBiasState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(if body {
                    &body_shadow_layout
                } else {
                    &shadow_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shadow_shader,
                    entry_point: Some(if body { "vs_body" } else { "vs_main" }),
                    buffers: if body { &body_buffers } else { &world_buffers },
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: None,
                primitive: solid,
                depth_stencil: depth_state(bias),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let slope = wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        };
        let shadow_pipeline = depth_only("shadow_pipeline", false, slope);
        let body_shadow_pipeline = depth_only("body_shadow_pipeline", true, slope);
        let flat = wgpu::DepthBiasState::default();
        let depth_pipeline = depth_only("depth_pipeline", false, flat);
        let body_depth_pipeline = depth_only("body_depth_pipeline", true, flat);

        let vfx_pipeline = flat_pipeline(
            device,
            "vfx_pipeline",
            format!("{COMMON}\n{}", include_str!("shaders/vfx.wgsl")),
            &[&frame_bgl, &layouts.vfx_depth],
            &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Sprite>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_ATTRS,
            }],
            color_target(HDR, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)),
        );
        let bloom_pipeline = flat_pipeline(
            device,
            "bloom_pipeline",
            include_str!("shaders/bloom.wgsl").to_owned(),
            &[&layouts.bloom],
            &[],
            color_target(HDR, None),
        );
        let post_pipeline = flat_pipeline(
            device,
            "post_pipeline",
            format!("{COMMON}\n{}", include_str!("shaders/post_outline.wgsl")),
            &[&layouts.post],
            &[],
            color_target(target_format, None),
        );
        let fxaa_pipeline = flat_pipeline(
            device,
            "fxaa_pipeline",
            include_str!("shaders/fxaa.wgsl").to_owned(),
            &[&layouts.fxaa],
            &[],
            color_target(target_format, None),
        );

        let hud_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hud_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/hud.wgsl").into()),
        });
        let hud_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud_layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });

        let hud_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud_pipeline"),
            layout: Some(&hud_layout),
            vertex: wgpu::VertexState {
                module: &hud_shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<HudQuadGpu>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
                        wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x4,
                        },
                        wgpu::VertexAttribute {
                            offset: 16,
                            shader_location: 1,
                            format: wgpu::VertexFormat::Float32x4,
                        },
                    ],
                }],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &hud_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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

        let (cyl_v, cyl_i) = cylinder_mesh();
        let (gable_v, gable_i) = gable_mesh();
        let shape = |name: &str, v: &[Vertex], i: &[u32]| ShapeMesh {
            vertex_buf: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(name),
                contents: bytemuck::cast_slice(v),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            index_buf: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(name),
                contents: bytemuck::cast_slice(i),
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_count: i.len() as u32,
        };
        let shapes = [
            shape("shape_cube", CUBE_VERTICES, CUBE_INDICES),
            shape("shape_cylinder", &cyl_v, &cyl_i),
            shape("shape_gable", &gable_v, &gable_i),
        ];

        let targets = Self::create_targets(
            device,
            &layouts,
            &post_uniform_buf,
            &frame_uniform_buf,
            &linear_sampler,
            target_format,
            width.max(1),
            height.max(1),
        );

        Self {
            geom_pipeline,
            shadow_pipeline,
            depth_pipeline,
            body_geom_pipeline,
            body_shadow_pipeline,
            body_depth_pipeline,
            vfx_pipeline,
            bloom_pipeline,
            post_pipeline,
            fxaa_pipeline,
            hud_pipeline,
            frame_uniform_buf,
            post_uniform_buf,
            shadow_uniform_buf,
            frame_bind_group,
            shadow_view_bind_group,
            shadow_map_bind_group,
            moon_map_view,
            cube_map_view,
            linear_sampler,
            layouts,
            output_format: target_format,
            shapes,
            scenery: None,
            theme: WorldTheme::default(),
            drum_fires: Vec::new(),
            cutaway: true,
            mood: SceneMood::default(),
            smooth: true,
            rooms: Vec::new(),
            emitters: Vec::new(),
            struck: Default::default(),
            closed: Default::default(),
            rift_clock: std::cell::Cell::default(),
            calm_gates: Vec::new(),
            meshes: BTreeMap::new(),
            targets,
            warp: None,
            output_size: [width.max(1), height.max(1)],
        }
    }

    pub fn register_mesh(&mut self, device: &wgpu::Device, name: &str, mesh: &RenderMesh) {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() || mesh.submeshes.is_empty() {
            return;
        }
        // Builds the rig while loading, not in the first frame.
        let rigged = uc_anim::character_rig(name).is_some();
        let gpu_verts: Vec<Vertex> = mesh
            .vertices
            .iter()
            .map(|v| Vertex {
                position: v.position,
                normal: v.normal,
            })
            .collect();
        let bounds = mesh
            .submeshes
            .iter()
            .map(|s| {
                let start = (s.index_start as usize).min(mesh.indices.len());
                let end = (start + s.index_count as usize).min(mesh.indices.len());
                let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                for i in &mesh.indices[start..end] {
                    if let Some(v) = mesh.vertices.get(*i as usize) {
                        lo = lo.min(Vec3::from(v.position));
                        hi = hi.max(Vec3::from(v.position));
                    }
                }
                if lo.x <= hi.x {
                    ((lo + hi) * 0.5, (hi - lo) * 0.5)
                } else {
                    (Vec3::ZERO, Vec3::ZERO)
                }
            })
            .collect();
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("mesh_vertices_{name}")),
            contents: bytemuck::cast_slice(&gpu_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("mesh_indices_{name}")),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let part_buf = rigged.then(|| {
            let mut parts = vec![0u32; mesh.vertices.len()];
            for (i, s) in mesh.submeshes.iter().enumerate() {
                let start = (s.index_start as usize).min(mesh.indices.len());
                let end = (start + s.index_count as usize).min(mesh.indices.len());
                for v in &mesh.indices[start..end] {
                    if let Some(p) = parts.get_mut(*v as usize) {
                        *p = i as u32;
                    }
                }
            }
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("mesh_parts_{name}")),
                contents: bytemuck::cast_slice(&parts),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        self.meshes.insert(
            name.to_owned(),
            GpuMesh {
                vertex_buf,
                index_buf,
                index_count: mesh.indices.len() as u32,
                submeshes: mesh.submeshes.clone(),
                bounds,
                part_buf,
            },
        );
    }

    /// Replaces the level's visual-only decoration.
    pub(crate) fn load_scenery(&mut self, device: &wgpu::Device, spec: &WorldSpec) {
        let scene = crate::scenery::build_scenery(spec);
        self.theme = spec.theme;
        self.drum_fires = scene.fires;
        self.cutaway = scene.cutaway;
        self.rooms = scene.rooms;
        self.emitters = scene.emitters;
        self.struck.borrow_mut().clear();
        self.rift_clock.set(vfx::RiftClock::default());
        self.calm_gates = spec
            .siren_gates
            .iter()
            .map(|g| {
                let open = if g.shuts_on_siren {
                    g.open_offset
                } else {
                    Vec3::ZERO
                };
                (g.name.clone(), g.center + open)
            })
            .collect();
        let pieces = scene.pieces;
        let mut data: Vec<InstanceData> = Vec::with_capacity(pieces.len());
        // Sort key: batch first, then the chunk the piece stands in.
        let mut order: Vec<PlacedPiece> = pieces
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let m = &p.model;
                let half = m.x_axis.truncate().abs()
                    + m.y_axis.truncate().abs()
                    + m.z_axis.truncate().abs();
                let c = m.w_axis.truncate();
                let layer = if p.surface.cut_out() {
                    2
                } else {
                    usize::from(p.tall)
                };
                // Wires turn into dotted lines long before their length says they are small.
                let thin = {
                    let [a, b, c] = [m.x_axis, m.y_axis, m.z_axis].map(|v| v.truncate().length());
                    a + b + c - a.max(b).max(c) - a.min(b).min(c)
                };
                let class = if p.surface == Surface::Beacon {
                    REACH.len() - 1
                } else {
                    REACH
                        .iter()
                        .position(|(size, _)| half.max_element() <= *size)
                        .unwrap_or(REACH.len() - 1)
                        .min(if thin < 0.03 { 1 } else { REACH.len() - 1 })
                };
                // Rooms are small and full: finer pieces of map, so what is behind the camera stays out.
                let size = if p.zone > 0 { CHUNK / 7.0 } else { CHUNK / 2.0 };
                let row = (c.z / size).floor() as i32;
                let col = (c.x / size).floor() as i32;
                let key = (
                    layer * 100 + class * 10 + p.shape as usize,
                    p.zone as usize * 3 + p.phase as usize,
                    row,
                    // Snake through the rows, so neighbours in the list are neighbours on the map.
                    if row % 2 == 0 { col } else { -col },
                );
                (key, i, c - half, c + half)
            })
            .collect();
        order.sort_by_key(|(key, i, ..)| (*key, *i));
        let mut batches: Vec<SceneryBatch> = Vec::new();
        let mut last = None;
        for (key, i, lo, hi) in order {
            if last.map(|k: (usize, usize, i32, i32)| k.0) != Some(key.0) {
                batches.push(SceneryBatch {
                    shape: key.0 % 10,
                    layer: [Layer::Base, Layer::Tall, Layer::Cut][key.0 / 100],
                    reach: REACH[key.0 / 10 % 10].1,
                    chunks: Vec::new(),
                });
            }
            let chunks = &mut batches.last_mut().expect("just pushed").chunks;
            if last != Some(key) {
                chunks.push(SceneryChunk {
                    first: data.len() as u32,
                    count: 0,
                    lo,
                    hi,
                    zone: (key.1 / 3) as u8,
                    phase: (key.1 % 3) as u8,
                });
            }
            last = Some(key);
            let chunk = chunks.last_mut().expect("just pushed");
            chunk.count += 1;
            chunk.lo = chunk.lo.min(lo);
            chunk.hi = chunk.hi.max(hi);
            let p = &pieces[i];
            // Neighbours get different ids, so ink separates them.
            let id = 100.0 + (i % 61) as f32;
            data.push(InstanceData::new(
                p.model,
                [p.color, p.color, p.color, p.ember],
                [id, p.surface as u32 as f32, p.seed, 1.0],
            ));
        }
        self.scenery = (!data.is_empty()).then(|| SceneryGpu {
            instances: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("scenery_instances"),
                contents: bytemuck::cast_slice(&data),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            batches,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn create_targets(
        device: &wgpu::Device,
        layouts: &Layouts,
        post_uniform_buf: &wgpu::Buffer,
        frame_uniform_buf: &wgpu::Buffer,
        linear_sampler: &wgpu::Sampler,
        output_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> MrtTargets {
        let lit_tex = render_texture(device, "mrt_lit", width, height, HDR);
        let normal_tex = render_texture(device, "mrt_normal_mat", width, height, HDR);
        let depth_tex = render_texture(device, "mrt_depth", width, height, DEPTH);
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        let (lit_view, normal_view, depth_view) =
            (view(&lit_tex), view(&normal_tex), view(&depth_tex));
        let (bw, bh) = ((width / 4).max(1), (height / 4).max(1));
        let bloom_a = render_view(device, "bloom_a", bw, bh, HDR);
        let bloom_b = render_view(device, "bloom_b", bw, bh, HDR);
        let ldr_view = render_view(device, "ldr_picture", width, height, output_format);

        let bloom_step = |params: [f32; 4], src: &wgpu::TextureView| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bloom_params"),
                contents: bytemuck::cast_slice(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            bind(
                device,
                "bloom_bg",
                &layouts.bloom,
                &[
                    buf.as_entire_binding(),
                    wgpu::BindingResource::TextureView(src),
                    wgpu::BindingResource::Sampler(linear_sampler),
                ],
            )
        };
        let bloom_steps = [
            bloom_step(
                [1.0 / width as f32, 1.0 / height as f32, 1.0, 0.0],
                &lit_view,
            ),
            bloom_step([1.8 / bw as f32, 0.0, 0.0, 0.0], &bloom_a),
            bloom_step([0.0, 1.8 / bh as f32, 0.0, 0.0], &bloom_b),
        ];

        let post_bind_group = bind(
            device,
            "post_bg",
            &layouts.post,
            &[
                post_uniform_buf.as_entire_binding(),
                wgpu::BindingResource::TextureView(&lit_view),
                wgpu::BindingResource::TextureView(&normal_view),
                wgpu::BindingResource::TextureView(&depth_view),
                frame_uniform_buf.as_entire_binding(),
                wgpu::BindingResource::TextureView(&bloom_a),
                wgpu::BindingResource::Sampler(linear_sampler),
            ],
        );
        let vfx_depth_bind_group = bind(
            device,
            "vfx_depth_bg",
            &layouts.vfx_depth,
            &[wgpu::BindingResource::TextureView(&depth_view)],
        );
        let fxaa_bind_group = bind(
            device,
            "fxaa_bg",
            &layouts.fxaa,
            &[
                wgpu::BindingResource::TextureView(&ldr_view),
                wgpu::BindingResource::Sampler(linear_sampler),
                wgpu::BindingResource::TextureView(&depth_view),
                post_uniform_buf.as_entire_binding(),
            ],
        );

        MrtTargets {
            width,
            height,
            lit_tex,
            normal_tex,
            depth_tex,
            lit_view,
            normal_view,
            depth_view,
            post_bind_group,
            vfx_depth_bind_group,
            bloom_a,
            bloom_b,
            bloom_steps,
            ldr_view,
            fxaa_bind_group,
        }
    }

    pub(crate) fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.output_size = [width.max(1), height.max(1)];
        let [w, h] = match &self.warp {
            Some(warp) => FrameWarp::drawn_size(warp.guard_part(), self.output_size),
            None => self.output_size,
        };
        if self.targets.width != w || self.targets.height != h {
            self.targets = Self::create_targets(
                device,
                &self.layouts,
                &self.post_uniform_buf,
                &self.frame_uniform_buf,
                &self.linear_sampler,
                self.output_format,
                w,
                h,
            );
        }
        if let Some(warp) = &mut self.warp {
            let shared = Shared {
                post: &self.layouts.post,
                vfx_depth: &self.layouts.vfx_depth,
                fxaa: &self.layouts.fxaa,
                post_uniforms: &self.post_uniform_buf,
                frame_uniforms: &self.frame_uniform_buf,
                sampler: &self.linear_sampler,
                format: self.output_format,
            };
            warp.resize(device, &shared, &self.targets, self.output_size);
        }
    }

    /// Turns Frame Warp on with a hidden border of this part of the picture on every side, or off.
    /// While it is on, draw with `output_view: None` and finish with `encode_warp`, `aim_warp`.
    pub(crate) fn set_frame_warp(&mut self, device: &wgpu::Device, guard_part: Option<f32>) {
        if self.warp.as_ref().map(FrameWarp::guard_part) == guard_part {
            return;
        }
        self.warp = guard_part.map(|part| FrameWarp::new(device, self.output_format, part));
        self.resize(device, self.output_size[0], self.output_size[1]);
    }

    pub(crate) fn warps(&self) -> bool {
        self.warp.is_some()
    }

    pub(crate) fn encode_warp(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
    ) {
        if let Some(warp) = &self.warp {
            warp.encode(encoder, output, self.smooth.then_some(&self.fxaa_pipeline));
        }
    }

    pub(crate) fn aim_warp(&self, queue: &wgpu::Queue, aim: &WarpAim) {
        if let Some(warp) = &self.warp {
            warp.aim(queue, aim);
        }
    }

    /// Centre of the glowing lantern glass on the posed hero mesh, in world space.
    fn lantern_glass(&self, world: &World, poses: &ActorPoses) -> Option<Vec3> {
        let pid = world.primary_player()?;
        let tf = world.transforms.get(&pid)?;
        let mesh = self.meshes.get(&world.mesh_assets.get(&pid)?.0)?;
        let model = Mat4::from_scale_rotation_translation(tf.scale, tf.rotation, tf.position);
        let sub = mesh
            .submeshes
            .iter()
            .position(|s| s.ember_intensity >= 0.8)?;
        Some((model * poses.part(pid, sub)).transform_point3(mesh.bounds[sub].0))
    }

    /// Collects everything the simulation wants drawn, grouped into instanced draws.
    fn gather_draws(
        &self,
        world: &World,
        poses: &ActorPoses,
        eye: Vec3,
        view_proj: &Mat4,
    ) -> (Vec<InstanceData>, Vec<u32>, Vec<Draw<'_>>) {
        let player = world.primary_player();
        let lantern_lit = player
            .and_then(|pid| world.players.get(&pid))
            .is_some_and(|p| p.lantern_lit);
        let mut batches: BTreeMap<(MeshKey<'_>, Role, bool), Vec<InstanceData>> = BTreeMap::new();

        for (eid, mesh_ref) in &world.mesh_assets {
            if out_of_play(world, *eid) {
                continue;
            }
            let Some((name, gpu_mesh)) = self.meshes.get_key_value(&mesh_ref.0) else {
                continue;
            };
            let Some(tf) = world.transforms.get(eid) else {
                continue;
            };
            let style = world.styles.get(eid).copied().unwrap_or_default();
            let rift = world.rift_portals.get(eid);
            let is_player = Some(*eid) == player;
            let role = if is_player { Role::Player } else { Role::Solid };
            let mut scale = tf.scale;
            if let Some(r) = rift
                && self.theme == WorldTheme::ModernCity
            {
                // Black glass grows out of the street around the wound. Before that: nothing.
                let up = if r.sealed {
                    1.0
                } else if r.active {
                    vfx::rocks_up(self.rift_clock.get().age(r))
                } else {
                    0.0
                };
                if up <= 0.0 {
                    continue;
                }
                scale *= Vec3::new(0.6 + 0.4 * up, up, 0.6 + 0.4 * up);
            }
            let model = Mat4::from_scale_rotation_translation(scale, tf.rotation, tf.position);
            let burning = world.monsters.get(eid).is_some_and(|m| m.burn_timer > 0.0);

            // A prop that nothing moves can go into the depth passes as one piece.
            let covered: u32 = gpu_mesh.submeshes.iter().map(|s| s.index_count).sum();
            let merged = gpu_mesh.submeshes.len() > 1
                && covered == gpu_mesh.index_count
                && rift.is_none()
                && !poses.0.contains_key(eid);
            if merged {
                batches
                    .entry((MeshKey::Whole(name.as_str()), role, false))
                    .or_default()
                    .push(InstanceData::new(model, [0.0; 4], [0.0; 4]));
            }

            // A posed character is one draw, so all its parts stay together and in order.
            let body = gpu_mesh.part_buf.is_some() && poses.0.contains_key(eid);
            // Far across the city a figure is a few pixels of haze.
            if body && !is_player && tf.position.distance(eye) > FIGURE_REACH {
                continue;
            }
            // Nor is anyone behind the camera drawn, unless their shadow could fall into the picture.
            if body && !is_player && tf.position.distance(eye) > FIGURE_SHADOW_REACH {
                let (lo, hi) = (tf.position - FIGURE_ROOM, tf.position + FIGURE_ROOM);
                if !box_seen(lo, hi, view_proj) {
                    continue;
                }
            }

            for (sub_idx, submesh) in gpu_mesh.submeshes.iter().enumerate() {
                let end_idx = submesh.index_start.saturating_add(submesh.index_count);
                if !body && submesh.index_count < 3 || end_idx > gpu_mesh.index_count {
                    continue;
                }
                let mut ember = submesh.ember_intensity;
                if let Some(r) = rift {
                    // The burning core of an open Rift is drawn as the tear effect instead.
                    if r.active && !r.sealed && ember > 1.0 {
                        continue;
                    }
                    if !r.active {
                        ember = 0.0;
                    }
                }
                if is_player && !lantern_lit {
                    ember = 0.0;
                }
                let surface = entity_surface(world, *eid, Some(sub_idx), self.theme);
                let mat_id = style.material_id.saturating_add(submesh.material_id_offset);
                let c = poses.tint(*eid, sub_idx, submesh.base_color);
                batches
                    .entry(if body {
                        (MeshKey::Body(name.as_str()), role, false)
                    } else {
                        (MeshKey::Custom(name.as_str(), sub_idx), role, merged)
                    })
                    .or_default()
                    .push(InstanceData::new(
                        model * poses.part(*eid, sub_idx),
                        [c[0], c[1], c[2], ember],
                        [
                            mat_id as f32,
                            surface as u32 as f32,
                            seed_of(eid.index as u64 * 64 + sub_idx as u64),
                            if burning { -1.0 } else { 0.0 },
                        ],
                    ));
            }
        }

        // Entities without a registered mesh are drawn as a box or a cylinder.
        for (eid, mesh) in &world.meshes {
            if out_of_play(world, *eid) {
                continue;
            }
            let core = world.remnant_pickups.contains_key(eid);
            let bits = if core {
                Some(items::core(seed_of(eid.index as u64)))
            } else if world.bell_decoys.contains_key(eid) {
                items::item("item_bell", size_of(mesh))
            } else {
                let name = world.names.get(eid);
                name.and_then(|n| items::item(&n.0, size_of(mesh)))
            };
            if let Some(bits) = bits {
                let Some(tf) = world.transforms.get(eid) else {
                    continue;
                };
                for b in bits {
                    let down = if core { vfx::CORE_LIES } else { Vec3::ZERO };
                    let at = tf.position + down + tf.rotation * b.at;
                    let model =
                        Mat4::from_scale_rotation_translation(b.half, tf.rotation * b.turn, at);
                    let (seed, paper) = b
                        .picture
                        .map_or((0.5, 0.0), |n| ((n as f32 + 0.4) / 16.0, -1.0));
                    batches
                        .entry((MeshKey::Shape(b.shape as usize), Role::Solid, false))
                        .or_default()
                        .push(InstanceData::new(
                            model,
                            if b.surface == Surface::Lamp {
                                [1.0, 0.42, 0.10, b.tone]
                            } else {
                                [b.tone, b.tone, b.tone, paper]
                            },
                            [121.0, b.surface as u32 as f32, seed, 1.0],
                        ));
                }
                continue;
            }
            let has_mesh = world
                .mesh_assets
                .get(eid)
                .is_some_and(|m| self.meshes.contains_key(&m.0));
            // Whatever is neither near, where it may cast a shadow, nor in sight is left out early.
            let size = match *mesh {
                PrimitiveMesh::Box { half_extents } => half_extents.length(),
                PrimitiveMesh::Cylinder {
                    radius,
                    half_height,
                } => radius + half_height,
            };
            if let Some(tf) = world.transforms.get(eid) {
                let around = Vec3::splat(size * tf.scale.max_element());
                let (lo, hi) = (tf.position - around, tf.position + around);
                if tf.position.distance(eye) > SHADOW_REACH + around.x
                    && !box_seen(lo, hi, view_proj)
                {
                    continue;
                }
            }
            let stand_in = world
                .names
                .get(eid)
                .is_some_and(|n| is_stand_in(&n.0) || is_replaced(&n.0, self.theme));
            if has_mesh || stand_in || vfx::is_tear_box(world, *eid) {
                continue;
            }
            let Some(tf) = world.transforms.get(eid) else {
                continue;
            };
            let style = world.styles.get(eid).copied().unwrap_or_default();
            let surface = entity_surface(world, *eid, None, self.theme);
            let (half_extents, shape) = match *mesh {
                PrimitiveMesh::Box { half_extents }
                    if matches!(surface, Surface::Barrel | Surface::Drum) =>
                {
                    (half_extents, Shape::Cylinder)
                }
                PrimitiveMesh::Box { half_extents } => (half_extents, Shape::Cube),
                PrimitiveMesh::Cylinder {
                    radius,
                    half_height,
                } => (Vec3::new(radius, half_height, radius), Shape::Cylinder),
            };
            // Player, monster and NPC origins are at the feet.
            let foot_origin = surface == Surface::Character;
            let scale = half_extents * tf.scale;
            let pos = if foot_origin {
                tf.position + Vec3::new(0.0, scale.y, 0.0)
            } else {
                tf.position
            };
            let role = if Some(*eid) == player {
                Role::Player
            } else if matches!(
                surface,
                Surface::Gate
                    | Surface::BlastDoor
                    | Surface::Oil
                    | Surface::GlazedDoor
                    | Surface::Lamp
                    | Surface::Mesh
            ) {
                Role::NoShadow
            } else if self.theme == WorldTheme::ModernCity && pos.y + scale.y > STUMP * 1.5 {
                Role::Building
            } else {
                Role::Solid
            };
            let name = world.names.get(eid).map(|n| n.0.as_str()).unwrap_or("");
            let seed = facade_seed(name, seed_of(eid.index as u64 * 64));
            if role == Role::Building {
                let half = Vec3::new(scale.x, STUMP * 0.5, scale.z);
                let low = Mat4::from_scale_rotation_translation(
                    half,
                    tf.rotation,
                    Vec3::new(pos.x, STUMP * 0.5, pos.z),
                );
                if pos.y - scale.y < STUMP {
                    batches
                        .entry((MeshKey::Shape(shape as usize), Role::Stump, false))
                        .or_default()
                        .push(InstanceData::new(low, [0.0; 4], [0.0; 4]));
                }
            }
            // Fire runs across spilled oil from one side to the other.
            let unit = world
                .oil_pools
                .get(eid)
                .filter(|p| p.ignited)
                .map_or(1.0, |p| 1.0 + vfx::fire_spread(p));
            let mut c = style.base_color;
            let mut ember = style.ember_intensity;
            if self.theme == WorldTheme::ModernCity && style.material_id == 6 {
                // Ordinary street lamps burn pale here; ember orange is kept for danger.
                c = [0.62; 3];
                ember = 0.0;
            }
            batches
                .entry((MeshKey::Shape(shape as usize), role, false))
                .or_default()
                .push(InstanceData::new(
                    Mat4::from_scale_rotation_translation(scale, tf.rotation, pos),
                    [c[0], c[1], c[2], ember],
                    [style.material_id as f32, surface as u32 as f32, seed, unit],
                ));
        }

        let mut instances = Vec::with_capacity(batches.values().map(Vec::len).sum());
        let mut draws = Vec::with_capacity(batches.len());
        let mut firsts = Vec::new();
        for ((key, role, merged), batch) in batches {
            // Middle and half size of the mesh, before the instance matrix.
            let local = match key {
                MeshKey::Shape(_) => vec![(Vec3::ZERO, Vec3::ONE)],
                MeshKey::Custom(name, sub) => vec![self.meshes[name].bounds[sub]],
                MeshKey::Whole(name) | MeshKey::Body(name) => self.meshes[name].bounds.clone(),
            };
            if let MeshKey::Body(_) = key {
                // One entry per body, so that each is left out where it cannot be seen.
                // `draw_world` joins neighbours again.
                for parts in batch.chunks(local.len()) {
                    let (lo, hi) = reach_of(parts.iter().zip(&local));
                    draws.push(Draw {
                        key,
                        role,
                        merged,
                        first: firsts.len() as u32,
                        count: 1,
                        lo,
                        hi,
                    });
                    firsts.push(instances.len() as u32);
                    instances.extend_from_slice(parts);
                }
                continue;
            }
            let (lo, hi) = reach_of(
                batch
                    .iter()
                    .flat_map(|inst| local.iter().map(move |b| (inst, b))),
            );
            draws.push(Draw {
                key,
                role,
                merged,
                first: instances.len() as u32,
                count: batch.len() as u32,
                lo,
                hi,
            });
            instances.extend_from_slice(&batch);
        }
        (instances, firsts, draws)
    }

    /// True while the alarm is on: a siren door has left its place, or a Rift is open.
    /// Lets rooms take on the look of the time after the attack (or before it), one by one,
    /// each while it is out of sight. The first frame of a level shows the right state at once.
    fn strike_rooms(&self, after: bool, view_proj: &Mat4) {
        let mut struck = self.struck.borrow_mut();
        if struck.is_empty() {
            *struck = vec![after; self.rooms.len() + 1];
        }
        for (room, now) in self.rooms.iter().zip(struck.iter_mut().skip(1)) {
            if *now != after && !box_seen(room.lo, room.hi, view_proj) {
                *now = after;
            }
        }
    }

    /// A room without windows shows nothing to somebody far off who is not next door either.
    fn close_rooms(&self, eye: Vec3) {
        let reach = Vec3::splat(0.5);
        let touch = |a: &Room, b: &Room| {
            (a.lo - reach).cmplt(b.hi).all() && (a.hi + reach).cmpgt(b.lo).all()
        };
        let here = self.rooms.iter().find(|r| r.holds(eye));
        let mut closed = self.closed.borrow_mut();
        closed.clear();
        closed.push(false);
        closed.extend(self.rooms.iter().map(|r| {
            r.windows.is_none()
                && (eye.clamp(r.lo, r.hi) - eye).length() > 9.0
                && !here.is_some_and(|h| touch(h, r))
        }));
    }

    fn siren(&self, world: &World) -> bool {
        let rift = world.rift_portals.values().any(|r| r.active && !r.sealed);
        rift || (!self.calm_gates.is_empty()
            && world.names.iter().any(|(id, n)| {
                n.0.starts_with("gate_")
                    && world.transforms.get(id).is_some_and(|t| {
                        self.calm_gates
                            .iter()
                            .any(|(name, p)| *name == n.0 && p.distance(t.position) > 0.05)
                    })
            }))
    }

    /// Records the world draws that `keep` lets through. Returns (draw calls, triangles).
    fn draw_world(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instances: Option<&wgpu::Buffer>,
        draws: &[Draw<'_>],
        view: &SceneryView<'_>,
        bodies: &BodyPass<'_>,
        keep: impl Fn(&Draw<'_>) -> bool,
    ) -> (u32, u32) {
        let (mut calls, mut tris) = (0, 0);
        let struck = self.struck.borrow();
        let closed = self.closed.borrow();
        if let Some(scenery) = &self.scenery {
            pass.set_vertex_buffer(1, scenery.instances.slice(..));
            for batch in &scenery.batches {
                let wanted = match batch.layer {
                    Layer::Base => true,
                    Layer::Tall => view.tall,
                    Layer::Cut => view.cut,
                };
                if !wanted {
                    continue;
                }
                let shape = &self.shapes[batch.shape];
                pass.set_vertex_buffer(0, shape.vertex_buf.slice(..));
                pass.set_index_buffer(shape.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                // Crumbs throw no shadow that could be seen from further away.
                let reach = if view.shadow && batch.reach < 30.0 {
                    11.0
                } else {
                    batch.reach
                };
                let radius = view.radius.min(reach);
                let mut run = 0..0;
                let mut flush = |pass: &mut wgpu::RenderPass<'_>, run: std::ops::Range<u32>| {
                    if !run.is_empty() {
                        calls += 1;
                        tris += (run.end - run.start) * (shape.index_count / 3);
                        pass.draw_indexed(0..shape.index_count, 0, run);
                    }
                };
                for c in &batch.chunks {
                    if closed.get(c.zone as usize) == Some(&true) {
                        continue;
                    }
                    if c.phase > 0 {
                        let hit = struck.get(c.zone as usize).copied().unwrap_or(false);
                        if hit != (c.phase == 2) {
                            continue;
                        }
                    }
                    let near = view.from.clamp(c.lo, c.hi) - view.from;
                    if near.length() > radius || !box_seen(c.lo, c.hi, view.view_proj) {
                        continue;
                    }
                    if run.end != c.first {
                        flush(pass, run);
                        run = c.first..c.first;
                    }
                    run.end = c.first + c.count;
                }
                flush(pass, run);
            }
        }
        if let Some(buf) = instances {
            pass.set_vertex_buffer(1, buf.slice(..));
            for d in draws
                .iter()
                .filter(|d| !matches!(d.key, MeshKey::Body(_)) && keep(d))
            {
                let range = match d.key {
                    MeshKey::Shape(i) => {
                        let s = &self.shapes[i];
                        pass.set_vertex_buffer(0, s.vertex_buf.slice(..));
                        pass.set_index_buffer(s.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        0..s.index_count
                    }
                    MeshKey::Custom(name, sub) => {
                        let m = &self.meshes[name];
                        pass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                        pass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        let s = &m.submeshes[sub];
                        s.index_start..s.index_start + s.index_count
                    }
                    MeshKey::Whole(name) => {
                        let m = &self.meshes[name];
                        pass.set_vertex_buffer(0, m.vertex_buf.slice(..));
                        pass.set_index_buffer(m.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        0..m.index_count
                    }
                    MeshKey::Body(_) => continue,
                };
                tris += d.count * ((range.end - range.start) / 3);
                calls += 1;
                pass.draw_indexed(range, 0, d.first..d.first + d.count);
            }
        }
        // Whole characters come last, because they need their own pipeline.
        if let Some(data) = bodies.data {
            let mut wanted = draws
                .iter()
                .filter(|d| matches!(d.key, MeshKey::Body(_)) && keep(d))
                .peekable();
            if wanted.peek().is_some() {
                pass.set_pipeline(bodies.pipeline);
                pass.set_bind_group(bodies.group, &data.parts, &[]);
                pass.set_vertex_buffer(1, data.firsts.slice(..));
            }
            while let Some(d) = wanted.next() {
                let MeshKey::Body(name) = d.key else { continue };
                let mesh = &self.meshes[name];
                let Some(part_buf) = &mesh.part_buf else {
                    continue;
                };
                let mut run = d.first..d.first + d.count;
                while let Some(next) = wanted.next_if(|n| n.key == d.key && n.first == run.end) {
                    run.end += next.count;
                }
                pass.set_vertex_buffer(0, mesh.vertex_buf.slice(..));
                pass.set_vertex_buffer(2, part_buf.slice(..));
                pass.set_index_buffer(mesh.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                tris += (run.end - run.start) * (mesh.index_count / 3);
                calls += 1;
                pass.draw_indexed(0..mesh.index_count, 0, run);
            }
        }
        (calls, tris)
    }

    pub(crate) fn encode_world(
        &mut self,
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
            up,
            fov_y_deg,
            flags,
            post_fx,
            hud_quads,
            poses,
        } = input;
        // Out of `self` while drawing, because the draw lists borrow the meshes.
        let mut warp = self.warp.take_if(|_| output_view.is_none());
        let fov_y_deg = warp.as_ref().map_or(fov_y_deg, |w| w.drawn_fov(fov_y_deg));
        let guard = warp.as_ref().map_or([0.0; 2], FrameWarp::guard);
        let width = self.targets.width;
        let height = self.targets.height;
        let aspect = (width as f32) / (height as f32).max(1.0);
        // A camera high over the city has nothing close to it, and needs the depth precision to
        // keep roads, kerbs and yards apart from hundreds of metres away.
        let near = (eye.y * 0.05).clamp(NEAR_PLANE, 4.0);
        let near = if eye.y < 12.0 { NEAR_PLANE } else { near };
        let proj = Mat4::perspective_rh(fov_y_deg.to_radians(), aspect, near, FAR_PLANE);
        let view = Mat4::look_at_rh(eye, target, up);
        let view_proj = proj * view;
        let on = |b: bool| if b { 1.0f32 } else { 0.0 };

        let modern = self.theme == WorldTheme::ModernCity;
        let day = if modern {
            self.mood.daylight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.rift_clock
            .set(self.rift_clock.get().tick(world, post_fx.time_secs));
        let rift = vfx::rift_stage(world, eye, self.rift_clock.get());
        self.strike_rooms(day < 0.5, &view_proj);
        self.close_rooms(eye);
        let struck = self.struck.borrow().clone();
        // Lamps that hang in a room decide whether it has current. The simulation turns one off
        // by setting its intensity to zero.
        let lit: Vec<f32> = self
            .rooms
            .iter()
            .map(|r| {
                let lamps = world.lights.iter().filter_map(|(id, l)| {
                    let at = world.transforms.get(id)?.position;
                    r.holds(at).then_some(l.intensity)
                });
                (lamps.fold(0.0, f32::max) / 0.5).min(1.0)
            })
            .collect();
        // Steps and other rooms without a lamp of their own get what falls in from next door.
        let lit: Vec<f32> = self
            .rooms
            .iter()
            .zip(&lit)
            .map(|(r, own)| {
                let has = |p: &Room| {
                    world.lights.iter().any(|(id, _)| {
                        world
                            .transforms
                            .get(id)
                            .is_some_and(|t| p.holds(t.position))
                    })
                };
                if has(r) {
                    return *own;
                }
                let reach = Vec3::splat(0.4);
                let touch = self.rooms.iter().zip(&lit).filter(|(o, _)| {
                    (o.lo - reach).cmplt(r.hi).all() && (o.hi + reach).cmpgt(r.lo).all()
                });
                touch.fold(0.0, |m: f32, (_, l)| m.max(l * 0.6))
            })
            .collect();
        let frame_view = FrameView {
            lit: &lit,
            day,
            rift,
            rooms: &self.rooms,
            emitters: &self.emitters,
            struck: &struck,
            eye,
            time: post_fx.time_secs,
            reduced_flash: post_fx.reduced_flash,
            theme: self.theme,
            drum_fires: &self.drum_fires,
        };
        let lantern = vfx::lantern_position(world, self.lantern_glass(world, poses));
        let lights = vfx::gather_lights(world, frame_view, lantern);
        let mut lights_gpu = [PointLightGpu::zeroed(); MAX_LIGHTS];
        for (slot, l) in lights_gpu.iter_mut().zip(&lights) {
            *slot = PointLightGpu {
                pos_radius: [l.pos.x, l.pos.y, l.pos.z, l.radius],
                color_intensity: [l.color[0], l.color[1], l.color[2], l.intensity],
            };
        }

        let mut near_rooms: Vec<(&Room, f32)> =
            self.rooms.iter().zip(lit.iter().copied()).collect();
        near_rooms.sort_by(|a, b| {
            let d = |r: &Room| (eye.clamp(r.lo, r.hi) - eye).length_squared();
            d(a.0).total_cmp(&d(b.0))
        });
        near_rooms.truncate(ROOMS);
        let mut room_corners = [[0.0f32; 4]; 3 * ROOMS];
        for (i, (r, power)) in near_rooms.iter().enumerate() {
            // No windows: they are infinitely far away.
            let w = r.windows.unwrap_or(Vec3::splat(1.0e5));
            room_corners[i * 3] = [r.lo.x, r.lo.y, r.lo.z, w.x];
            room_corners[i * 3 + 1] = [r.hi.x, r.hi.y, r.hi.z, w.z];
            let (wall, floor) = r.look.patterns();
            room_corners[i * 3 + 2] = [*power, r.owner as f32, wall as f32, floor as f32];
        }
        let mut light_rooms = [[-1.0f32; 4]; 2];
        for (i, l) in lights.iter().enumerate() {
            light_rooms[i / 4][i % 4] = if l.carried {
                -2.0
            } else {
                near_rooms
                    .iter()
                    .position(|(r, _)| r.holds(l.pos))
                    .map_or(-1.0, |k| k as f32)
            };
        }

        let moon_dir = MOON_DIR.lerp(SUN_DIR, day).normalize();
        let moon_view_proj = moon_matrix(moon_dir, eye, target);
        let shadow_lights = if flags.shadows {
            lights.len().min(SHADOW_LIGHTS)
        } else {
            0
        };
        let mut cube_faces = [[[0.0f32; 4]; 4]; 6 * SHADOW_LIGHTS];
        for (i, l) in lights.iter().take(shadow_lights).enumerate() {
            for (f, m) in cube_matrices(l.pos, l.near, l.radius).iter().enumerate() {
                cube_faces[i * 6 + f] = m.to_cols_array_2d();
            }
        }

        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            view: view.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            moon_view_proj: moon_view_proj.to_cols_array_2d(),
            eye_time: [eye.x, eye.y, eye.z, post_fx.time_secs],
            // w: 1 under the overcast sky of the modern world.
            moon_dir: [
                moon_dir.x,
                moon_dir.y,
                moon_dir.z,
                on(self.theme == WorldTheme::ModernCity),
            ],
            flags: [
                on(flags.cel_banding),
                on(flags.ember_accent),
                near,
                FAR_PLANE,
            ],
            flags2: [
                on(flags.shadows),
                on(post_fx.reduced_flash),
                shadow_lights as f32,
                on(flags.fog),
            ],
            light_count: [
                lights.len() as u32,
                u32::from(self.siren(world)),
                near_rooms.len() as u32,
                0,
            ],
            mood: [day, rift.map_or(0.0, |r| r.grow), 0.0, 0.0],
            rift: rift.filter(|_| modern).map_or([0.0, 0.0, 0.0, -2.0], |r| {
                [r.pos.x, r.pos.y, r.pos.z, r.age]
            }),
            light_rooms,
            rooms: room_corners,
            lights: lights_gpu,
            cube_faces,
        };
        queue.write_buffer(&self.frame_uniform_buf, 0, bytemuck::bytes_of(&frame_u));

        let tan_y = (fov_y_deg.to_radians() * 0.5).tan();
        let lens = if flags.depth_of_field {
            self.mood.letterbox.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let smooth = flags.antialias || lens > 0.0;
        self.smooth = smooth;
        let post_u = PostUniforms {
            flags: [
                on(flags.outlines),
                on(flags.fog),
                on(flags.ember_accent),
                on(flags.ssao),
            ],
            flags2: [
                on(flags.volumetric_fog),
                on(flags.contagion_fx),
                post_fx.contagion_intensity.clamp(0.0, 1.0),
                on(post_fx.reduced_flash),
            ],
            screen: [width as f32, height as f32, near, FAR_PLANE],
            extra: [post_fx.time_secs, tan_y * aspect, tan_y, 0.0],
            guard: [guard[0], guard[1], 0.0, 0.0],
            lens: [lens, eye.distance(target).max(0.6), 0.0, 0.0],
        };
        queue.write_buffer(&self.post_uniform_buf, 0, bytemuck::bytes_of(&post_u));

        let (instances, firsts, draws) = self.gather_draws(world, poses, eye, &view_proj);
        let instance_buf = (!instances.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            })
        });
        // Frame Warp needs the scene behind the hero, so they are drawn after everything else.
        let hero_last = warp.is_some();
        let body_data = instance_buf
            .as_ref()
            .filter(|_| !firsts.is_empty())
            .map(|buf| BodyData {
                firsts: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("body_firsts"),
                    contents: bytemuck::cast_slice(&firsts),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                parts: bind(
                    device,
                    "bodies_bg",
                    &self.layouts.bodies,
                    &[buf.as_entire_binding()],
                ),
            });
        let body_pass = |pipeline, group| BodyPass {
            pipeline,
            group,
            data: body_data.as_ref(),
        };
        let body_shadows = body_pass(&self.body_shadow_pipeline, 1);
        let body_depth = body_pass(&self.body_depth_pipeline, 1);
        let body_geom = body_pass(&self.body_geom_pipeline, 2);
        let (mut draw_calls, mut triangles) = (0u32, 0u32);
        let mut tally = |(c, t): (u32, u32)| {
            draw_calls += c;
            triangles += t;
        };

        // Pass 1: shadow maps for the moon and for the two most important lamps.
        let mut views = vec![0u8; UNIFORM_STEP as usize * SHADOW_VIEWS];
        {
            let mut store = |i: usize, m: &[[f32; 4]; 4]| {
                let at = i * UNIFORM_STEP as usize;
                views[at..at + 64].copy_from_slice(bytemuck::bytes_of(m));
            };
            store(CAMERA_VIEW, &frame_u.view_proj);
            store(0, &frame_u.moon_view_proj);
            for (i, m) in cube_faces.iter().enumerate().take(shadow_lights * 6) {
                store(i + 1, m);
            }
        }
        queue.write_buffer(&self.shadow_uniform_buf, 0, &views);
        let depth_pass =
            |encoder: &mut wgpu::CommandEncoder, label: &str, view: &wgpu::TextureView| {
                encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(label),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        occlusion_query_set: None,
                        timestamp_writes: None,
                    })
                    .forget_lifetime()
            };
        let with_tall = !self.cutaway || eye.y < CUTAWAY_HEIGHT;
        let moon_vp = Mat4::from_cols_array_2d(&frame_u.moon_view_proj);
        let camera_vp = Mat4::from_cols_array_2d(&frame_u.view_proj);
        let sight = |cut: bool, tall: bool, view_proj| SceneryView {
            tall,
            cut,
            from: eye,
            radius: f32::MAX,
            // The colour pass writes depth too, so crumbs need no first pass.
            shadow: !cut,
            view_proj,
        };
        let moon_scenery = sight(false, false, &moon_vp);
        let depth_scenery = sight(false, with_tall, &camera_vp);
        let colour_scenery = sight(true, with_tall, &camera_vp);
        if flags.shadows {
            {
                let mut pass = depth_pass(encoder, "moon_shadow_pass", &self.moon_map_view);
                pass.set_pipeline(&self.shadow_pipeline);
                pass.set_bind_group(0, &self.shadow_view_bind_group, &[0]);
                // Upper storeys are left out, so moonlight still reaches the street.
                tally(self.draw_world(
                    &mut pass,
                    instance_buf.as_ref(),
                    &draws,
                    &moon_scenery,
                    &body_shadows,
                    |d| d.casts() && d.seen(&moon_vp),
                ));
            }
            if shadow_lights > 0 {
                let mut pass = depth_pass(encoder, "lamp_shadow_pass", &self.cube_map_view);
                pass.set_pipeline(&self.shadow_pipeline);
                for (i, light) in lights.iter().enumerate().take(shadow_lights) {
                    for face in 0..6u32 {
                        let tile = CUBE_TILE as f32;
                        pass.set_viewport(
                            face as f32 * tile,
                            i as f32 * tile,
                            tile,
                            tile,
                            0.0,
                            1.0,
                        );
                        pass.set_scissor_rect(
                            face * CUBE_TILE,
                            i as u32 * CUBE_TILE,
                            CUBE_TILE,
                            CUBE_TILE,
                        );
                        // The face before may have ended with characters.
                        pass.set_pipeline(&self.shadow_pipeline);
                        let offset = UNIFORM_STEP as u32 * (1 + i as u32 * 6 + face);
                        pass.set_bind_group(0, &self.shadow_view_bind_group, &[offset]);
                        let face_vp = Mat4::from_cols_array_2d(&cube_faces[i * 6 + face as usize]);
                        tally(self.draw_world(
                            &mut pass,
                            instance_buf.as_ref(),
                            &draws,
                            &SceneryView {
                                tall: false,
                                cut: false,
                                from: light.pos,
                                radius: light.radius,
                                shadow: true,
                                view_proj: &face_vp,
                            },
                            &body_shadows,
                            |d| {
                                (matches!(d.role, Role::Solid | Role::Stump)
                                    || (d.role == Role::Player && !light.carried))
                                    && !d.merged
                                    && d.within(light.pos, light.radius)
                                    && d.seen(&face_vp)
                            },
                        ));
                    }
                }
            }
        }

        // Pass 2: camera depth, so hidden houses and floors cost no shading. Things with cut-out
        // holes (gates, spilled oil) wait for the next pass.
        {
            let mut pass = depth_pass(encoder, "camera_depth_pass", &self.targets.depth_view);
            pass.set_pipeline(&self.depth_pipeline);
            pass.set_bind_group(
                0,
                &self.shadow_view_bind_group,
                &[(UNIFORM_STEP as usize * CAMERA_VIEW) as u32],
            );
            tally(self.draw_world(
                &mut pass,
                instance_buf.as_ref(),
                &draws,
                &depth_scenery,
                &body_depth,
                |d| d.in_depth() && d.seen(&camera_vp) && !(hero_last && d.role == Role::Player),
            ));
        }

        // Pass 3: geometry (lit HDR + view normal / outline id).
        {
            let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
            let mut rpass = geometry_pass(encoder, &self.targets, clear);
            rpass.set_pipeline(&self.geom_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
            rpass.set_bind_group(1, &self.shadow_map_bind_group, &[]);
            tally(self.draw_world(
                &mut rpass,
                instance_buf.as_ref(),
                &draws,
                &colour_scenery,
                &body_geom,
                |d| {
                    !matches!(d.key, MeshKey::Whole(_))
                        && d.role != Role::Stump
                        && d.seen(&camera_vp)
                        && !(hero_last && d.role == Role::Player)
                },
            ));
        }
        if let Some(warp) = &mut warp {
            let hero = |d: &Draw<'_>| {
                d.role == Role::Player && !matches!(d.key, MeshKey::Whole(_)) && d.seen(&camera_vp)
            };
            let around = draws
                .iter()
                .filter(|d| hero(d))
                .map(|d| (d.lo, d.hi))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            warp.keep_world(encoder, &self.targets, around, &camera_vp);
            if around.is_some() {
                let mut rpass = geometry_pass(encoder, &self.targets, wgpu::LoadOp::Load);
                rpass.set_pipeline(&self.geom_pipeline);
                rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                rpass.set_bind_group(1, &self.shadow_map_bind_group, &[]);
                // A radius below zero leaves out the scenery, which is drawn already.
                let no_scenery = SceneryView {
                    radius: -1.0,
                    ..sight(false, false, &camera_vp)
                };
                tally(self.draw_world(
                    &mut rpass,
                    instance_buf.as_ref(),
                    &draws,
                    &no_scenery,
                    &body_geom,
                    hero,
                ));
            }
        }

        // Pass 4: Rift tears, flames, embers, ash and mist, blended into the lit picture.
        let sprites = vfx::gather_sprites(world, frame_view, flags);
        if !sprites.is_empty() {
            let sprite_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vfx_sprites"),
                contents: bytemuck::cast_slice(&sprites),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let mut pass = color_pass(
                encoder,
                "vfx_pass",
                &self.targets.lit_view,
                wgpu::LoadOp::Load,
            );
            pass.set_pipeline(&self.vfx_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.set_bind_group(1, &self.targets.vfx_depth_bind_group, &[]);
            pass.set_vertex_buffer(0, sprite_buf.slice(..));
            pass.draw(0..6, 0..sprites.len() as u32);
            tally((1, sprites.len() as u32 * 2));
            drop(pass);
            if let Some(mut pass) = warp.as_ref().and_then(|w| w.world_vfx_pass(encoder)) {
                pass.set_pipeline(&self.vfx_pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(0, sprite_buf.slice(..));
                pass.draw(0..6, 0..sprites.len() as u32);
                tally((1, sprites.len() as u32 * 2));
            }
        }

        // Pass 5: quarter-size glow from everything that burns.
        if flags.ember_accent {
            let t = &self.targets;
            for (step, view) in t
                .bloom_steps
                .iter()
                .zip([&t.bloom_a, &t.bloom_b, &t.bloom_a])
            {
                let mut pass = color_pass(
                    encoder,
                    "bloom_pass",
                    view,
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                );
                pass.set_pipeline(&self.bloom_pipeline);
                pass.set_bind_group(0, step, &[]);
                pass.draw(0..3, 0..1);
                tally((1, 1));
            }
        }

        // Pass 6: sky, occlusion, fog, ink outlines and tone mapping, then edge smoothing.
        {
            let post_view = match output_view {
                Some(view) if !smooth => view,
                _ => &self.targets.ldr_view,
            };
            let mut pass = color_pass(
                encoder,
                "ink_post_pass",
                post_view,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
            pass.set_pipeline(&self.post_pipeline);
            pass.set_bind_group(0, &self.targets.post_bind_group, &[]);
            pass.draw(0..3, 0..1);
            tally((1, 1));
        }
        let Some(output_view) = output_view else {
            // Smoothing, HUD and the rest follow after the warp.
            if let Some(warp) = &warp {
                warp.finish_world(queue, encoder, &self.post_pipeline, near);
            }
            self.warp = warp;
            return (draw_calls, triangles);
        };
        if smooth {
            let mut pass = color_pass(
                encoder,
                "fxaa_pass",
                output_view,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
            pass.set_pipeline(&self.fxaa_pipeline);
            pass.set_bind_group(0, &self.targets.fxaa_bind_group, &[]);
            pass.draw(0..3, 0..1);
            tally((1, 1));
        }

        // Pass 7: Minimal Ink & Ember HUD overlay quads (stamina, health, lantern, bells, alert).
        let hud_drawn = flags.hud && !hud_quads.is_empty();
        if hud_drawn {
            let gpu_quads: Vec<HudQuadGpu> = hud_quads
                .iter()
                .map(|q| HudQuadGpu {
                    rect: [q.x, q.y, q.w, q.h],
                    color: q.color,
                })
                .collect();
            let hud_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("hud_quads"),
                contents: bytemuck::cast_slice(&gpu_quads),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let mut hud_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hud_overlay_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: output_view,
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
            hud_pass.set_pipeline(&self.hud_pipeline);
            hud_pass.set_vertex_buffer(0, hud_buf.slice(..));
            hud_pass.draw(0..6, 0..gpu_quads.len() as u32);
        }

        if hud_drawn {
            tally((1, hud_quads.len() as u32 * 2));
        }
        (draw_calls, triangles)
    }
}

/// The pass that writes lit colour and view normals over an existing camera depth.
fn geometry_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    targets: &MrtTargets,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    let color = |view| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("mrt_geom_pass"),
        color_attachments: &[color(&targets.lit_view), color(&targets.normal_view)],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &targets.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        occlusion_query_set: None,
        timestamp_writes: None,
    })
}

/// How a batch takes part in shadows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Solid,
    /// Left out of the shadows of the lantern they carry.
    Player,
    NoShadow,
    /// A tall building as the eye sees it. Its shadow comes from a `Stump`.
    Building,
    /// Lowest storeys of a tall building, for shadows only: whole towers would leave every
    /// street without a single moonlit wall.
    Stump,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MeshKey<'a> {
    Shape(usize),
    Custom(&'a str, usize),
    /// All parts of a prop at once. Only for depth, where colour does not matter.
    Whole(&'a str),
    /// A posed character with all its parts.
    Body(&'a str),
}

/// Box around mesh boxes (middle, half size) after their instance matrices.
fn reach_of<'a>(parts: impl Iterator<Item = (&'a InstanceData, &'a (Vec3, Vec3))>) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for (inst, (c, h)) in parts {
        let m = Mat4::from_cols_array_2d(&inst.model);
        let c = m.transform_point3(*c);
        let h = m.x_axis.truncate().abs() * h.x
            + m.y_axis.truncate().abs() * h.y
            + m.z_axis.truncate().abs() * h.z;
        lo = lo.min(c - h);
        hi = hi.max(c + h);
    }
    (lo, hi)
}

struct Draw<'a> {
    key: MeshKey<'a>,
    role: Role,
    /// Part of a prop that a `Whole` draw already puts into the depth passes.
    merged: bool,
    first: u32,
    count: u32,
    /// Box around the whole batch as drawn, so an animated body is judged by where it lies.
    lo: Vec3,
    hi: Vec3,
}

impl Draw<'_> {
    fn in_depth(&self) -> bool {
        !matches!(self.role, Role::NoShadow | Role::Stump) && !self.merged
    }

    fn casts(&self) -> bool {
        !matches!(self.role, Role::NoShadow | Role::Building) && !self.merged
    }

    fn within(&self, p: Vec3, radius: f32) -> bool {
        (p.clamp(self.lo, self.hi) - p).length() < radius
    }

    /// False when the box lies completely outside one side of the view.
    fn seen(&self, view_proj: &Mat4) -> bool {
        box_seen(self.lo, self.hi, view_proj)
    }
}

/// False when the box lies completely outside one side of the view.
fn box_seen(lo: Vec3, hi: Vec3, view_proj: &Mat4) -> bool {
    let mut outside = [true; 6];
    for i in 0..8 {
        let pick = |bit: usize, lo: f32, hi: f32| if i & bit == 0 { lo } else { hi };
        let corner = Vec3::new(
            pick(1, lo.x, hi.x),
            pick(2, lo.y, hi.y),
            pick(4, lo.z, hi.z),
        );
        let c = *view_proj * corner.extend(1.0);
        for (out, beyond) in outside.iter_mut().zip([
            c.x < -c.w,
            c.x > c.w,
            c.y < -c.w,
            c.y > c.w,
            c.z < 0.0,
            c.z > c.w,
        ]) {
            *out &= beyond;
        }
    }
    !outside.contains(&true)
}

/// Monsters that wait inside a Rift, or were cleared away after death, are parked far below
/// the street.
fn out_of_play(world: &World, id: EntityId) -> bool {
    world.monsters.get(&id).is_some_and(|m| {
        m.brain.dormant
            || (!m.alive
                && world
                    .transforms
                    .get(&id)
                    .is_some_and(|tf| tf.position.y < -10.0))
    })
}

/// Orthographic view from the moon over the ground ahead of the camera. It moves in whole
/// texels, otherwise shadow edges would crawl while walking.
fn moon_matrix(dir: Vec3, eye: Vec3, target: Vec3) -> Mat4 {
    let mut ahead = target - eye;
    ahead.y = 0.0;
    let center = Vec3::new(eye.x, 0.0, eye.z) + ahead.normalize_or_zero() * (MOON_HALF * 0.55);
    let look = Mat4::look_at_rh(Vec3::ZERO, dir, Vec3::Y);
    let texel = 2.0 * MOON_HALF / MOON_MAP as f32;
    let c = look.transform_point3(center);
    let (cx, cy) = ((c.x / texel).round() * texel, (c.y / texel).round() * texel);
    let proj = Mat4::orthographic_rh(
        cx - MOON_HALF,
        cx + MOON_HALF,
        cy - MOON_HALF,
        cy + MOON_HALF,
        -c.z - 45.0,
        -c.z + 45.0,
    );
    proj * look
}

/// The six views around a lamp: +x, -x, +y, -y, +z, -z.
fn cube_matrices(pos: Vec3, near: f32, far: f32) -> [Mat4; 6] {
    // A hair wider than 90 degrees, so filtering at the seams has something to read.
    let proj = Mat4::perspective_rh(2.0 * (1.012f32).atan(), 1.0, near, far.max(near + 0.1));
    [
        (Vec3::X, Vec3::Y),
        (Vec3::NEG_X, Vec3::Y),
        (Vec3::Y, Vec3::Z),
        (Vec3::NEG_Y, Vec3::Z),
        (Vec3::Z, Vec3::Y),
        (Vec3::NEG_Z, Vec3::Y),
    ]
    .map(|(dir, up)| proj * Mat4::look_to_rh(pos, dir, up))
}

pub(crate) struct RenderPassInput<'a> {
    /// `None` keeps the finished picture inside the pipeline for `encode_warp`.
    pub(crate) output_view: Option<&'a wgpu::TextureView>,
    pub(crate) world: &'a World,
    pub(crate) eye: Vec3,
    pub(crate) target: Vec3,
    /// Upward direction of the picture. Not straight up while the camera is tilted.
    pub(crate) up: Vec3,
    pub(crate) fov_y_deg: f32,
    pub(crate) flags: RenderFlags,
    pub(crate) post_fx: PostEffectsState,
    pub(crate) hud_quads: &'a [HudQuad],
    pub(crate) poses: &'a ActorPoses,
}
