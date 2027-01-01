//! Single-pass MRT Ink & Ember (Style A) `wgpu` renderer with headless offscreen PNG
//! capture (`HeadlessRenderer`) and optional interactive `winit` viewer (`InteractiveApp`).

mod animate;
mod app;
mod camera;
mod headless;
mod overlay;
mod pipeline;
mod scenery;
mod screens;
mod surfaces;
mod text;
mod vfx;
mod warp;

pub use animate::{ActorAnimator, ActorPoses, Carried, Gesture, StepPhase};
pub use app::{FrameReport, LagTest, measure_input_lag, run_interactive, run_interactive_prologue};
pub use overlay::LiveInfo;
pub use headless::HeadlessRenderer;
pub use screens::{MenuItem, MenuSettings, OverlayScreen};

use serde::{Deserialize, Serialize};
use thiserror::Error;

fn default_true() -> bool {
    true
}

/// Runtime toggle flags allowing A/B timing and inspection of each visual pass.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderFlags {
    pub outlines: bool,
    pub cel_banding: bool,
    pub fog: bool,
    #[serde(default = "default_true")]
    pub volumetric_fog: bool,
    #[serde(default = "default_true")]
    pub ssao: bool,
    pub ember_accent: bool,
    #[serde(default = "default_true")]
    pub contagion_fx: bool,
    #[serde(default = "default_true")]
    pub hud: bool,
    /// Shadow maps for the moon and the two most important lamps.
    #[serde(default = "default_true")]
    pub shadows: bool,
    /// Embers, falling ash, smoke and ground mist. Fire and Rifts are always drawn.
    #[serde(default = "default_true")]
    pub particles: bool,
    /// Edge smoothing on the finished picture.
    #[serde(default = "default_true")]
    pub antialias: bool,
    /// Slide the finished picture to the newest mouse position. Only acts in the game window.
    #[serde(default = "default_true")]
    pub frame_warp: bool,
    /// Soft background and darker corners, only while the black bars of a scene are in.
    #[serde(default = "default_true")]
    pub depth_of_field: bool,
}

impl Default for RenderFlags {
    fn default() -> Self {
        Self {
            outlines: true,
            cel_banding: true,
            fog: true,
            volumetric_fog: true,
            ssao: true,
            ember_accent: true,
            contagion_fx: true,
            hud: true,
            shadows: true,
            particles: true,
            antialias: true,
            frame_warp: true,
            depth_of_field: true,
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
                volumetric_fog: false,
                ssao: false,
                ember_accent: true,
                contagion_fx: true,
                hud: true,
                shadows: false,
                particles: false,
                antialias: false,
                frame_warp: true,
                depth_of_field: false,
            },
            QualityPreset::Medium => RenderFlags {
                outlines: true,
                cel_banding: true,
                fog: true,
                volumetric_fog: false,
                ssao: true,
                ember_accent: true,
                contagion_fx: true,
                hud: true,
                shadows: true,
                particles: true,
                antialias: true,
                frame_warp: true,
                depth_of_field: false,
            },
            QualityPreset::High => RenderFlags::default(),
        }
    }
}

/// Dynamic post-process parameters driven by simulation state and accessibility flags.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct PostEffectsState {
    pub contagion_intensity: f32,
    pub time_secs: f32,
    pub reduced_flash: bool,
}

/// What the story asks of the picture: time of day and the camera of a cinematic moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneMood {
    /// 1 = a clear ordinary day, 0 = the grim light of an invasion.
    pub daylight: f32,
    /// Black bars, 0 to 1. Depth of field follows them when its flag is on.
    pub letterbox: f32,
}

impl From<&uc_ui::HudState> for SceneMood {
    fn from(hud: &uc_ui::HudState) -> Self {
        Self {
            daylight: hud.daylight.clamp(0.0, 1.0),
            letterbox: hud.letterbox.clamp(0.0, 1.0),
        }
    }
}

/// CPU-side vertex uploaded for registered multi-part Ink & Ember meshes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// Material submesh slice inside a registered [`RenderMesh`].
#[derive(Clone, Debug, PartialEq)]
pub struct RenderSubmesh {
    pub index_start: u32,
    pub index_count: u32,
    pub base_color: [f32; 3],
    pub ember_intensity: f32,
    pub material_id_offset: u32,
}

/// Multi-part indexed mesh registered on the renderer (feet/base anchored at `y = 0.0`).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderMesh {
    pub vertices: Vec<RenderVertex>,
    pub indices: Vec<u32>,
    pub submeshes: Vec<RenderSubmesh>,
}

/// Single entry returned by [`HeadlessRenderer::render_bench_matrix`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BenchEntry {
    pub preset_name: String,
    pub flags: RenderFlags,
    pub metrics: RenderMetrics,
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

pub(crate) fn mesh_asset_to_render_mesh(asset: &uc_anim::MeshAsset) -> RenderMesh {
    RenderMesh {
        vertices: asset
            .vertices
            .iter()
            .map(|v| RenderVertex {
                position: v.position,
                normal: v.normal,
            })
            .collect(),
        indices: asset.indices.clone(),
        submeshes: asset
            .submeshes
            .iter()
            .map(|s| RenderSubmesh {
                index_start: s.index_start,
                index_count: s.index_count,
                base_color: s.base_color,
                ember_intensity: s.ember_intensity,
                material_id_offset: s.material_id_offset,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uc_core::Vec3;
    use uc_core::WorldId;
    use uc_ecs::{MeshAssetRef, PointLight, SurfaceStyle, Transform3D};
    use uc_ecs::{PrimitiveMesh, World};
    use uc_world::CameraBookmark;

    #[test]
    fn quality_preset_flags_match_targets() {
        let low = QualityPreset::Low.to_flags();
        assert_eq!(
            low,
            RenderFlags {
                outlines: true,
                cel_banding: true,
                fog: false,
                volumetric_fog: false,
                ssao: false,
                ember_accent: true,
                contagion_fx: true,
                hud: true,
                shadows: false,
                particles: false,
                antialias: false,
                frame_warp: true,
                depth_of_field: false,
            }
        );

        let medium = QualityPreset::Medium.to_flags();
        assert_eq!(
            medium,
            RenderFlags {
                outlines: true,
                cel_banding: true,
                fog: true,
                volumetric_fog: false,
                ssao: true,
                ember_accent: true,
                contagion_fx: true,
                hud: true,
                shadows: true,
                particles: true,
                antialias: true,
                frame_warp: true,
                depth_of_field: false,
            }
        );

        let high = QualityPreset::High.to_flags();
        assert_eq!(high, RenderFlags::default());
        assert!(high.volumetric_fog && high.ssao && high.contagion_fx && high.hud);
        assert!(high.shadows && high.particles && high.antialias);
    }

    #[test]
    fn custom_render_mesh_renders_headless_png_and_bench_matrix() {
        let mut world = World::new(WorldId(1));

        // Entity with both a registered multi-part mesh and a PrimitiveMesh fallback to verify override.
        let hero = world.spawn(Transform3D::from_translation(Vec3::new(0.0, 0.0, 0.0)));
        world
            .mesh_assets
            .insert(hero, MeshAssetRef("tailor_dummy".into()));
        world.meshes.insert(
            hero,
            PrimitiveMesh::Box {
                half_extents: Vec3::new(0.3, 0.9, 0.25),
            },
        );
        world.styles.insert(
            hero,
            SurfaceStyle {
                base_color: [0.22, 0.23, 0.25],
                ember_intensity: 0.0,
                material_id: 20,
            },
        );

        let light = world.spawn(Transform3D::from_translation(Vec3::new(1.2, 1.8, 1.4)));
        world.lights.insert(
            light,
            PointLight {
                color: [1.0, 0.38, 0.08],
                intensity: 2.2,
                radius: 8.0,
            },
        );

        // Build a 2-submesh multi-part mesh (coat prism + thin ember stitch seam).
        let vertices = vec![
            // Coat front quad (2 tris)
            RenderVertex {
                position: [-0.35, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            RenderVertex {
                position: [0.35, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            RenderVertex {
                position: [0.35, 1.8, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            RenderVertex {
                position: [-0.35, 1.8, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            // Ember stitch seam quad (2 tris)
            RenderVertex {
                position: [-0.04, 0.4, 0.02],
                normal: [0.0, 0.0, 1.0],
            },
            RenderVertex {
                position: [0.04, 0.4, 0.02],
                normal: [0.0, 0.0, 1.0],
            },
            RenderVertex {
                position: [0.04, 1.5, 0.02],
                normal: [0.0, 0.0, 1.0],
            },
            RenderVertex {
                position: [-0.04, 1.5, 0.02],
                normal: [0.0, 0.0, 1.0],
            },
        ];
        let indices = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        let submeshes = vec![
            RenderSubmesh {
                index_start: 0,
                index_count: 6,
                base_color: [0.22, 0.23, 0.25],
                ember_intensity: 0.0,
                material_id_offset: 0,
            },
            RenderSubmesh {
                index_start: 6,
                index_count: 6,
                base_color: [1.0, 0.36, 0.05],
                ember_intensity: 1.6,
                material_id_offset: 1,
            },
        ];
        let custom_mesh = RenderMesh {
            vertices,
            indices,
            submeshes,
        };

        let mut renderer = HeadlessRenderer::new(160, 90).expect("headless renderer init");
        renderer.register_mesh("tailor_dummy", &custom_mesh);

        let cam = CameraBookmark {
            name: "test_cam".into(),
            eye: Vec3::new(0.0, 1.2, 3.2),
            target: Vec3::new(0.0, 0.9, 0.0),
            fov_y_deg: 60.0,
        };

        let out_path = std::env::temp_dir().join("uc_render_v2_custom_mesh_test.png");
        let metrics = renderer
            .render_to_png_with_state(
                &world,
                &cam,
                RenderFlags {
                    hud: false,
                    shadows: false,
                    particles: false,
                    antialias: false,
                    frame_warp: true,
                    depth_of_field: false,
                    ..RenderFlags::default()
                },
                PostEffectsState {
                    contagion_intensity: 0.6,
                    time_secs: 0.4,
                    reduced_flash: true,
                },
                None,
                &out_path,
            )
            .expect("render custom mesh PNG");

        let meta = std::fs::metadata(&out_path).expect("output PNG metadata");
        assert!(meta.len() > 0, "rendered PNG must be non-empty");
        assert!(metrics.triangles > 0, "expected rendered triangles > 0");
        // 2 custom submeshes (2 tris each), drawn at once for depth and one by one for
        // colour, + 3 glow passes + the ink post pass (1 tri each).
        assert_eq!(metrics.triangles, 12);
        assert_eq!(metrics.draw_calls, 7);
        let _ = std::fs::remove_file(&out_path);

        let bench = renderer
            .render_bench_matrix(&world, &cam, 0.75)
            .expect("render bench matrix");
        assert_eq!(bench.len(), 8);
        let names: Vec<&str> = bench.iter().map(|e| e.preset_name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "high_all_on",
                "no_volumetric",
                "no_ssao",
                "no_outlines",
                "medium_preset",
                "low_preset_iris_xe",
                "contagion_active",
                "bare_baseline",
            ]
        );
    }
}
