//! Deterministic procedural mesh library, glTF 2.0 `.glb` I/O and validation,
//! skeletal pose blending, and game-feel state for UniqueCore (Style A: Ink & Ember).

mod characters;
mod props;
mod rig;
mod sculpt;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use gltf::json;
use gltf::json::validation::Checked::Valid;
use gltf::json::validation::USize64;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{AccessibilityConfig, Mat4, Quat, Vec3};

pub use rig::{CharacterRig, bone, character_rig};

const GLB_MAGIC: [u8; 4] = *b"glTF";
const GLB_VERSION: u32 = 2;
const GLB_HEADER_BYTES: usize = 12;
const CHUNK_HEADER_BYTES: usize = 8;
const EMBER_BASE_RGB: [f32; 3] = [1.0, 0.28, 0.04];
const MATERIAL_META_SEP: &str = "|mat:";
const MATERIAL_EMBER_SEP: &str = ":ember:";

/// Errors returned by glTF/GLB encoding, decoding, and asset I/O.
#[derive(Error, Debug)]
pub enum AnimError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("glTF error: {0}")]
    Gltf(String),
    #[error("invalid mesh: {0}")]
    InvalidMesh(String),
}

/// Interleaved vertex representation used by procedural and imported meshes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// Material-grouped triangle slice within a [`MeshAsset`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Submesh {
    pub name: String,
    pub index_start: u32,
    pub index_count: u32,
    pub base_color: [f32; 3],
    pub ember_intensity: f32,
    pub material_id_offset: u32,
}

/// Deterministic indexed triangle mesh with Style A submesh material metadata.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MeshAsset {
    pub name: String,
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub submeshes: Vec<Submesh>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl MeshAsset {
    /// Constructs a [`MeshAsset`] and computes exact axis-aligned bounds.
    pub fn from_parts(
        name: impl Into<String>,
        vertices: Vec<MeshVertex>,
        indices: Vec<u32>,
        submeshes: Vec<Submesh>,
    ) -> Self {
        let (bounds_min, bounds_max) = compute_bounds(&vertices);
        Self {
            name: name.into(),
            vertices,
            indices,
            submeshes,
            bounds_min,
            bounds_max,
        }
    }

    /// Vertical height in meters (`bounds_max.y - bounds_min.y`).
    pub fn height(&self) -> f32 {
        (self.bounds_max.y - self.bounds_min.y).max(0.0)
    }

    /// Total triangle count across the index buffer.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Diagnostic report returned by [`inspect_glb`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GlbInspectReport {
    pub name: String,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub submesh_count: usize,
    pub height_m: f32,
    pub foot_min_y: f32,
    pub normals_valid: bool,
    pub has_ember_submesh: bool,
    pub expected_height_m: Option<f32>,
    pub within_scale: bool,
    pub issues: Vec<String>,
}

fn compute_bounds(vertices: &[MeshVertex]) -> (Vec3, Vec3) {
    let Some(first) = vertices.first() else {
        return (Vec3::ZERO, Vec3::ZERO);
    };
    let mut min = Vec3::from_array(first.position);
    let mut max = min;
    for v in &vertices[1..] {
        let p = Vec3::from_array(v.position);
        min = min.min(p);
        max = max.max(p);
    }
    (min, max)
}

fn validate_mesh_for_encode(asset: &MeshAsset) -> Result<(), AnimError> {
    if asset.vertices.is_empty() {
        return Err(AnimError::InvalidMesh("mesh has no vertices".into()));
    }
    if asset.indices.is_empty() || !asset.indices.len().is_multiple_of(3) {
        return Err(AnimError::InvalidMesh(
            "mesh indices must be non-empty and a multiple of 3".into(),
        ));
    }
    if asset.submeshes.is_empty() {
        return Err(AnimError::InvalidMesh("mesh has no submeshes".into()));
    }
    for v in &asset.vertices {
        if v.position.iter().any(|c| !c.is_finite()) || v.normal.iter().any(|c| !c.is_finite()) {
            return Err(AnimError::InvalidMesh(
                "mesh contains non-finite vertex attributes".into(),
            ));
        }
    }
    let vert_count = asset.vertices.len();
    let idx_count = asset.indices.len();
    for sub in &asset.submeshes {
        if sub.index_count == 0 || !sub.index_count.is_multiple_of(3) {
            return Err(AnimError::InvalidMesh(format!(
                "submesh '{}' has invalid index_count {}",
                sub.name, sub.index_count
            )));
        }
        let start = sub.index_start as usize;
        let end = start
            .checked_add(sub.index_count as usize)
            .ok_or_else(|| AnimError::InvalidMesh("submesh index range overflow".into()))?;
        if end > idx_count {
            return Err(AnimError::InvalidMesh(format!(
                "submesh '{}' range {}..{} exceeds index buffer length {}",
                sub.name, start, end, idx_count
            )));
        }
        for &idx in &asset.indices[start..end] {
            if idx as usize >= vert_count {
                return Err(AnimError::InvalidMesh(format!(
                    "submesh '{}' index {} out of bounds for {} vertices",
                    sub.name, idx, vert_count
                )));
            }
        }
    }
    Ok(())
}

fn encode_material_name(sub: &Submesh) -> String {
    let ember = if sub.ember_intensity.is_finite() && sub.ember_intensity > 0.0 {
        sub.ember_intensity
    } else {
        0.0
    };
    format!(
        "{}{MATERIAL_META_SEP}{}{MATERIAL_EMBER_SEP}{:.4}",
        sub.name, sub.material_id_offset, ember
    )
}

fn decode_material_meta(
    raw_name: Option<&str>,
    fallback_name: &str,
    fallback_id: u32,
    emissive: [f32; 3],
) -> (String, u32, f32) {
    if let Some(name) = raw_name
        && let Some((part_name, meta)) = name.rsplit_once(MATERIAL_META_SEP)
        && let Some((id_str, ember_str)) = meta.split_once(MATERIAL_EMBER_SEP)
        && let (Ok(id_offset), Ok(ember_val)) = (id_str.parse::<u32>(), ember_str.parse::<f32>())
    {
        let clean_name = if part_name.is_empty() {
            fallback_name.to_string()
        } else {
            part_name.to_string()
        };
        let ember = if ember_val.is_finite() && ember_val > 0.0 {
            ember_val
        } else {
            0.0
        };
        return (clean_name, id_offset, ember);
    }

    let name = raw_name
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name)
        .to_string();
    let max_emissive = emissive
        .into_iter()
        .fold(0.0_f32, |acc, v| if v.is_finite() { acc.max(v) } else { acc });
    (name, fallback_id, max_emissive)
}

fn push_f32_le(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32_le(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn pad_to_four(bytes: &mut Vec<u8>, pad_byte: u8) {
    let rem = bytes.len() % 4;
    if rem != 0 {
        bytes.resize(bytes.len() + (4 - rem), pad_byte);
    }
}

/// Encodes a [`MeshAsset`] as a spec-compliant glTF 2.0 binary (`.glb`) buffer.
///
/// The JSON chunk is padded with ASCII spaces (`0x20`), the BIN chunk is padded
/// with zero bytes (`0x00`), and the header byte length equals
/// `12 + 8 + json_padded.len() + 8 + bin_padded.len()`.
///
/// Because `gltf` is compiled with `features = ["utils", "names"]` (without
/// `extras`), exact `ember_intensity` and `material_id_offset` values are
/// encoded in each material's name alongside standard PBR `baseColorFactor` and
/// `emissiveFactor`.
pub fn encode_glb_bytes(asset: &MeshAsset) -> Result<Vec<u8>, AnimError> {
    validate_mesh_for_encode(asset)?;

    let (bounds_min, bounds_max) = compute_bounds(&asset.vertices);
    let vertex_count = asset.vertices.len();

    let mut bin_bytes = Vec::with_capacity(vertex_count * 24 + asset.indices.len() * 4);
    let pos_offset = 0usize;
    for v in &asset.vertices {
        for c in v.position {
            push_f32_le(&mut bin_bytes, c);
        }
    }
    let pos_len = bin_bytes.len() - pos_offset;

    let norm_offset = bin_bytes.len();
    for v in &asset.vertices {
        for c in v.normal {
            push_f32_le(&mut bin_bytes, c);
        }
    }
    let norm_len = bin_bytes.len() - norm_offset;

    let idx_offset = bin_bytes.len();
    for &idx in &asset.indices {
        push_u32_le(&mut bin_bytes, idx);
    }
    let idx_len = bin_bytes.len() - idx_offset;
    pad_to_four(&mut bin_bytes, 0x00);

    let mut root = json::Root {
        asset: json::Asset {
            generator: Some("UniqueCore uc-anim".to_string()),
            version: "2.0".to_string(),
            ..Default::default()
        },
        ..Default::default()
    };

    let buffer = root.push(json::Buffer {
        byte_length: USize64::from(bin_bytes.len()),
        extensions: None,
        extras: Default::default(),
        name: Some(format!("{}_buffer", asset.name)),
        uri: None,
    });

    let pos_view = root.push(json::buffer::View {
        buffer,
        byte_length: USize64::from(pos_len),
        byte_offset: Some(USize64::from(pos_offset)),
        byte_stride: None,
        extensions: None,
        extras: Default::default(),
        name: Some("positions".to_string()),
        target: Some(Valid(json::buffer::Target::ArrayBuffer)),
    });

    let norm_view = root.push(json::buffer::View {
        buffer,
        byte_length: USize64::from(norm_len),
        byte_offset: Some(USize64::from(norm_offset)),
        byte_stride: None,
        extensions: None,
        extras: Default::default(),
        name: Some("normals".to_string()),
        target: Some(Valid(json::buffer::Target::ArrayBuffer)),
    });

    let idx_view = root.push(json::buffer::View {
        buffer,
        byte_length: USize64::from(idx_len),
        byte_offset: Some(USize64::from(idx_offset)),
        byte_stride: None,
        extensions: None,
        extras: Default::default(),
        name: Some("indices".to_string()),
        target: Some(Valid(json::buffer::Target::ElementArrayBuffer)),
    });

    let pos_accessor = root.push(json::Accessor {
        buffer_view: Some(pos_view),
        byte_offset: Some(USize64(0)),
        count: USize64::from(vertex_count),
        component_type: Valid(json::accessor::GenericComponentType(
            json::accessor::ComponentType::F32,
        )),
        extensions: None,
        extras: Default::default(),
        type_: Valid(json::accessor::Type::Vec3),
        min: Some(json::Value::from(vec![
            bounds_min.x,
            bounds_min.y,
            bounds_min.z,
        ])),
        max: Some(json::Value::from(vec![
            bounds_max.x,
            bounds_max.y,
            bounds_max.z,
        ])),
        name: Some("POSITION".to_string()),
        normalized: false,
        sparse: None,
    });

    let norm_accessor = root.push(json::Accessor {
        buffer_view: Some(norm_view),
        byte_offset: Some(USize64(0)),
        count: USize64::from(vertex_count),
        component_type: Valid(json::accessor::GenericComponentType(
            json::accessor::ComponentType::F32,
        )),
        extensions: None,
        extras: Default::default(),
        type_: Valid(json::accessor::Type::Vec3),
        min: None,
        max: None,
        name: Some("NORMAL".to_string()),
        normalized: false,
        sparse: None,
    });

    let mut primitives = Vec::with_capacity(asset.submeshes.len());
    for sub in &asset.submeshes {
        let base_rgb = [
            sub.base_color[0].clamp(0.0, 1.0),
            sub.base_color[1].clamp(0.0, 1.0),
            sub.base_color[2].clamp(0.0, 1.0),
        ];
        let emissive = if sub.ember_intensity > 0.0 && sub.ember_intensity.is_finite() {
            let scale = sub.ember_intensity.clamp(0.0, 1.0);
            [
                EMBER_BASE_RGB[0] * scale,
                EMBER_BASE_RGB[1] * scale,
                EMBER_BASE_RGB[2] * scale,
            ]
        } else {
            [0.0, 0.0, 0.0]
        };

        let mat_index = root.push(json::Material {
            alpha_cutoff: None,
            alpha_mode: Valid(json::material::AlphaMode::Opaque),
            double_sided: false,
            name: Some(encode_material_name(sub)),
            pbr_metallic_roughness: json::material::PbrMetallicRoughness {
                base_color_factor: json::material::PbrBaseColorFactor([
                    base_rgb[0],
                    base_rgb[1],
                    base_rgb[2],
                    1.0,
                ]),
                base_color_texture: None,
                metallic_factor: json::material::StrengthFactor(0.0),
                roughness_factor: json::material::StrengthFactor(0.88),
                metallic_roughness_texture: None,
                extensions: None,
                extras: Default::default(),
            },
            normal_texture: None,
            occlusion_texture: None,
            emissive_texture: None,
            emissive_factor: json::material::EmissiveFactor(emissive),
            extensions: None,
            extras: Default::default(),
        });

        let sub_idx_accessor = root.push(json::Accessor {
            buffer_view: Some(idx_view),
            byte_offset: Some(USize64::from(sub.index_start as usize * 4)),
            count: USize64::from(sub.index_count as usize),
            component_type: Valid(json::accessor::GenericComponentType(
                json::accessor::ComponentType::U32,
            )),
            extensions: None,
            extras: Default::default(),
            type_: Valid(json::accessor::Type::Scalar),
            min: None,
            max: None,
            name: Some(format!("{}_indices", sub.name)),
            normalized: false,
            sparse: None,
        });

        let mut attributes = BTreeMap::new();
        attributes.insert(Valid(json::mesh::Semantic::Positions), pos_accessor);
        attributes.insert(Valid(json::mesh::Semantic::Normals), norm_accessor);

        primitives.push(json::mesh::Primitive {
            attributes,
            extensions: None,
            extras: Default::default(),
            indices: Some(sub_idx_accessor),
            material: Some(mat_index),
            mode: Valid(json::mesh::Mode::Triangles),
            targets: None,
        });
    }

    let mesh_index = root.push(json::Mesh {
        extensions: None,
        extras: Default::default(),
        name: Some(asset.name.clone()),
        primitives,
        weights: None,
    });

    let node_index = root.push(json::Node {
        name: Some(asset.name.clone()),
        mesh: Some(mesh_index),
        ..Default::default()
    });

    let scene_index = root.push(json::Scene {
        extensions: None,
        extras: Default::default(),
        name: Some(format!("{}_scene", asset.name)),
        nodes: vec![node_index],
    });
    root.scene = Some(scene_index);

    let mut json_bytes = json::serialize::to_vec(&root)
        .map_err(|e| AnimError::Gltf(format!("JSON serialize failed: {e}")))?;
    pad_to_four(&mut json_bytes, 0x20);

    let total_length =
        GLB_HEADER_BYTES + CHUNK_HEADER_BYTES + json_bytes.len() + CHUNK_HEADER_BYTES + bin_bytes.len();
    let total_len_u32 = u32::try_from(total_length)
        .map_err(|_| AnimError::Gltf("GLB exceeds 4 GiB header length limit".into()))?;

    let glb = gltf::binary::Glb {
        header: gltf::binary::Header {
            magic: GLB_MAGIC,
            version: GLB_VERSION,
            length: total_len_u32,
        },
        json: Cow::Owned(json_bytes),
        bin: Some(Cow::Owned(bin_bytes)),
    };
    glb.to_vec()
        .map_err(|e| AnimError::Gltf(format!("GLB encode failed: {e}")))
}

/// Writes a [`MeshAsset`] to disk as a binary `.glb`, creating parent directories if needed.
pub fn write_glb(asset: &MeshAsset, path: &Path) -> Result<(), AnimError> {
    let bytes = encode_glb_bytes(asset)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}

/// Parses a binary `.glb` buffer into a [`MeshAsset`].
pub fn load_glb_bytes(bytes: &[u8]) -> Result<MeshAsset, AnimError> {
    if bytes.len() < GLB_HEADER_BYTES {
        return Err(AnimError::Gltf("GLB buffer shorter than 12-byte header".into()));
    }
    let declared_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if declared_len < GLB_HEADER_BYTES || declared_len > bytes.len() {
        return Err(AnimError::Gltf(format!(
            "GLB header length {declared_len} invalid for {} bytes",
            bytes.len()
        )));
    }

    let glb = gltf::binary::Glb::from_slice(bytes)
        .map_err(|e| AnimError::Gltf(format!("GLB parse failed: {e}")))?;
    let bin_slice = glb.bin.as_deref();
    let doc = gltf::Gltf::from_slice(bytes)
        .map_err(|e| AnimError::Gltf(format!("glTF parse failed: {e}")))?;
    let blob = bin_slice.or(doc.blob.as_deref());

    let mut vertices: Vec<MeshVertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut submeshes: Vec<Submesh> = Vec::new();
    let mut asset_name: Option<String> = None;

    // Preserve shared vertex buffers across submeshes when transforms are identity.
    let mut shared_accessors: BTreeMap<(usize, Option<usize>, [u32; 16]), u32> = BTreeMap::new();

    let mut visit_node = |mesh: gltf::Mesh<'_>,
                          world_mat: Mat4,
                          is_identity: bool,
                          node_name: Option<&str>|
     -> Result<(), AnimError> {
        if asset_name.is_none() {
            asset_name = mesh
                .name()
                .or(node_name)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
        }
        let normal_mat = world_mat.inverse().transpose();
        let mat_key: [u32; 16] = world_mat.to_cols_array().map(f32::to_bits);

        for (prim_idx, primitive) in mesh.primitives().enumerate() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                return Err(AnimError::InvalidMesh(format!(
                    "primitive {prim_idx} uses unsupported mode {:?}",
                    primitive.mode()
                )));
            }
            let pos_accessor = primitive
                .get(&gltf::Semantic::Positions)
                .ok_or_else(|| AnimError::InvalidMesh("primitive missing POSITION".into()))?;
            let norm_accessor = primitive.get(&gltf::Semantic::Normals);
            let accessor_key = (
                pos_accessor.index(),
                norm_accessor.as_ref().map(gltf::Accessor::index),
                mat_key,
            );

            let reader = primitive.reader(|buffer| match buffer.source() {
                gltf::buffer::Source::Bin => blob,
                gltf::buffer::Source::Uri(_) => None,
            });

            let prim_indices: Vec<u32> = match reader.read_indices() {
                Some(iter) => iter.into_u32().collect(),
                None => {
                    let count = pos_accessor.count();
                    (0..count as u32).collect()
                }
            };
            if prim_indices.is_empty() || !prim_indices.len().is_multiple_of(3) {
                return Err(AnimError::InvalidMesh(format!(
                    "primitive {prim_idx} has invalid index count {}",
                    prim_indices.len()
                )));
            }

            let base_vertex = if let Some(&existing) = shared_accessors.get(&accessor_key) {
                existing
            } else {
                let positions: Vec<[f32; 3]> = reader
                    .read_positions()
                    .ok_or_else(|| AnimError::InvalidMesh("unreadable POSITION buffer".into()))?
                    .collect();
                if positions.is_empty() {
                    return Err(AnimError::InvalidMesh("primitive has 0 positions".into()));
                }
                let raw_normals: Option<Vec<[f32; 3]>> =
                    reader.read_normals().map(Iterator::collect);
                let start = u32::try_from(vertices.len())
                    .map_err(|_| AnimError::InvalidMesh("vertex count overflow".into()))?;

                if let Some(norms) = raw_normals {
                    if norms.len() != positions.len() {
                        return Err(AnimError::InvalidMesh(
                            "NORMAL count does not match POSITION count".into(),
                        ));
                    }
                    for (p, n) in positions.into_iter().zip(norms) {
                        let (pos, norm) = if is_identity {
                            (p, n)
                        } else {
                            let tp = world_mat.transform_point3(Vec3::from_array(p));
                            let tn = normal_mat
                                .transform_vector3(Vec3::from_array(n))
                                .normalize_or_zero();
                            (tp.to_array(), tn.to_array())
                        };
                        vertices.push(MeshVertex {
                            position: pos,
                            normal: norm,
                        });
                    }
                } else {
                    // Synthesize flat face normals if an external GLB omits NORMAL attributes.
                    let mut accum = vec![Vec3::ZERO; positions.len()];
                    let transformed: Vec<Vec3> = positions
                        .iter()
                        .map(|&p| {
                            let v = Vec3::from_array(p);
                            if is_identity {
                                v
                            } else {
                                world_mat.transform_point3(v)
                            }
                        })
                        .collect();
                    for &[t0, t1, t2] in prim_indices.as_chunks::<3>().0 {
                        let (i0, i1, i2) = (t0 as usize, t1 as usize, t2 as usize);
                        if i0 < transformed.len() && i1 < transformed.len() && i2 < transformed.len()
                        {
                            let face_n = (transformed[i1] - transformed[i0])
                                .cross(transformed[i2] - transformed[i0]);
                            accum[i0] += face_n;
                            accum[i1] += face_n;
                            accum[i2] += face_n;
                        }
                    }
                    for (p, n) in transformed.into_iter().zip(accum) {
                        let unit = n.normalize_or_zero();
                        vertices.push(MeshVertex {
                            position: p.to_array(),
                            normal: unit.to_array(),
                        });
                    }
                }
                shared_accessors.insert(accessor_key, start);
                start
            };

            let index_start = u32::try_from(indices.len())
                .map_err(|_| AnimError::InvalidMesh("index count overflow".into()))?;
            let sub_vert_limit = vertices.len() as u32;
            for local_idx in &prim_indices {
                let global_idx = base_vertex
                    .checked_add(*local_idx)
                    .ok_or_else(|| AnimError::InvalidMesh("index offset overflow".into()))?;
                if global_idx >= sub_vert_limit {
                    return Err(AnimError::InvalidMesh(format!(
                        "decoded index {global_idx} out of bounds for {sub_vert_limit} vertices"
                    )));
                }
                indices.push(global_idx);
            }

            let mat = primitive.material();
            let pbr = mat.pbr_metallic_roughness();
            let rgba = pbr.base_color_factor();
            let emissive = mat.emissive_factor();
            let fallback_name = format!("submesh_{}", submeshes.len());
            let fallback_id = submeshes.len() as u32;
            let (name, material_id_offset, ember_intensity) =
                decode_material_meta(mat.name(), &fallback_name, fallback_id, emissive);

            submeshes.push(Submesh {
                name,
                index_start,
                index_count: prim_indices.len() as u32,
                base_color: [rgba[0], rgba[1], rgba[2]],
                ember_intensity,
                material_id_offset,
            });
        }
        Ok(())
    };

    fn walk_node(
        node: gltf::Node<'_>,
        parent: Mat4,
        visit: &mut impl FnMut(gltf::Mesh<'_>, Mat4, bool, Option<&str>) -> Result<(), AnimError>,
    ) -> Result<(), AnimError> {
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world = parent * local;
        let is_identity = world == Mat4::IDENTITY;
        if let Some(mesh) = node.mesh() {
            visit(mesh, world, is_identity, node.name())?;
        }
        for child in node.children() {
            walk_node(child, world, visit)?;
        }
        Ok(())
    }

    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        for node in scene.nodes() {
            walk_node(node, Mat4::IDENTITY, &mut visit_node)?;
        }
    } else {
        for mesh in doc.meshes() {
            visit_node(mesh, Mat4::IDENTITY, true, None)?;
        }
    }

    if vertices.is_empty() || indices.is_empty() || submeshes.is_empty() {
        return Err(AnimError::InvalidMesh(
            "GLB contains no triangle geometry".into(),
        ));
    }

    Ok(MeshAsset::from_parts(
        asset_name.unwrap_or_else(|| "unnamed".to_string()),
        vertices,
        indices,
        submeshes,
    ))
}

/// Reads and parses a `.glb` file from disk into a [`MeshAsset`].
pub fn load_glb(path: &Path) -> Result<MeshAsset, AnimError> {
    let bytes = fs::read(path)?;
    load_glb_bytes(&bytes)
}

/// Validates geometry integrity, unit normals, ground contact, Style A ember
/// flags, and optional human/creature scale bounds.
pub fn inspect_glb(asset: &MeshAsset, expected_height: Option<f32>) -> GlbInspectReport {
    let mut issues = Vec::new();
    let triangle_count = asset.triangle_count();
    if triangle_count == 0 {
        issues.push("mesh contains zero triangles".to_string());
    }
    if asset.submeshes.is_empty() {
        issues.push("mesh contains zero submeshes".to_string());
    }

    let mut normals_valid = !asset.vertices.is_empty();
    for (i, v) in asset.vertices.iter().enumerate() {
        if v.position.iter().any(|c| !c.is_finite()) {
            issues.push(format!("vertex {i} has non-finite position"));
            normals_valid = false;
            break;
        }
        let n = Vec3::from_array(v.normal);
        let len = n.length();
        if !len.is_finite() || (len - 1.0).abs() > 0.05 {
            issues.push(format!("vertex {i} has invalid normal length {len:.4}"));
            normals_valid = false;
            break;
        }
    }

    let height_m = asset.height();
    let foot_min_y = asset.bounds_min.y;
    if !foot_min_y.is_finite() || foot_min_y.abs() > 0.15 {
        issues.push(format!(
            "foot_min_y {foot_min_y:.3}m is not grounded near y=0.0m"
        ));
    }

    let within_scale = if let Some(expected) = expected_height {
        let tolerance = (expected * 0.12).max(0.15);
        let ok = (height_m - expected).abs() <= tolerance;
        if !ok {
            issues.push(format!(
                "height {height_m:.3}m outside expected {expected:.3}m ± {tolerance:.3}m"
            ));
        }
        ok
    } else {
        true
    };

    let has_ember_submesh = asset.submeshes.iter().any(|s| s.ember_intensity > 0.0);

    GlbInspectReport {
        name: asset.name.clone(),
        vertex_count: asset.vertices.len(),
        triangle_count,
        submesh_count: asset.submeshes.len(),
        height_m,
        foot_min_y,
        normals_valid,
        has_ember_submesh,
        expected_height_m: expected_height,
        within_scale,
        issues,
    }
}

// ---------------------------------------------------------------------------
// Procedural Style A ("Ink & Ember") Geometry Library
// ---------------------------------------------------------------------------

/// Library of built-in Style A ("Ink & Ember") procedural meshes.
pub struct ProceduralMeshLibrary;

impl ProceduralMeshLibrary {
    /// Generates all 28 built-in assets with bases grounded at `y = 0.0` and
    /// distinct `material_id_offset` values per visual part.
    pub fn builtin() -> BTreeMap<String, MeshAsset> {
        characters::build_all()
            .into_iter()
            .map(|(mesh, _)| mesh)
            .chain(props::build_all())
            .map(|mesh| (mesh.name.clone(), mesh))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Deterministic Skeletal Rig & Pose Blending
// ---------------------------------------------------------------------------

/// Single joint in a hierarchical [`Skeleton`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_translation: Vec3,
    pub rest_rotation: Quat,
}

/// Hierarchical skeletal rig (capped to 32 joints by engine convention).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Skeleton {
    pub joints: Vec<Joint>,
}

impl Skeleton {
    /// Maximum recommended joint count per character skeleton.
    pub const MAX_JOINTS: usize = 32;

    /// Standard 16-joint humanoid skeleton aligned to `1.80 m` human scale.
    pub fn humanoid_default() -> Self {
        let j = |name: &str, parent: Option<usize>, pos: [f32; 3]| Joint {
            name: name.to_string(),
            parent,
            rest_translation: Vec3::from_array(pos),
            rest_rotation: Quat::IDENTITY,
        };
        Self {
            joints: vec![
                j("root", None, [0.0, 0.0, 0.0]),
                j("pelvis", Some(0), [0.0, 0.90, 0.0]),
                j("spine", Some(1), [0.0, 0.22, 0.0]),
                j("chest", Some(2), [0.0, 0.24, 0.0]),
                j("neck", Some(3), [0.0, 0.14, 0.0]),
                j("head", Some(4), [0.0, 0.14, 0.0]),
                j("shoulder_l", Some(3), [-0.18, 0.04, 0.0]),
                j("arm_l", Some(6), [-0.08, -0.04, 0.0]),
                j("forearm_l", Some(7), [0.0, -0.28, 0.0]),
                j("shoulder_r", Some(3), [0.18, 0.04, 0.0]),
                j("arm_r", Some(9), [0.08, -0.04, 0.0]),
                j("forearm_r", Some(10), [0.0, -0.28, 0.0]),
                j("thigh_l", Some(1), [-0.11, -0.04, 0.0]),
                j("shin_l", Some(12), [0.0, -0.44, 0.0]),
                j("thigh_r", Some(1), [0.11, -0.04, 0.0]),
                j("shin_r", Some(14), [0.0, -0.44, 0.0]),
            ],
        }
    }

    /// Towering 18-joint Stalker skeleton aligned to `3.02 m` height.
    pub fn stalker_default() -> Self {
        let j = |name: &str, parent: Option<usize>, pos: [f32; 3]| Joint {
            name: name.to_string(),
            parent,
            rest_translation: Vec3::from_array(pos),
            rest_rotation: Quat::IDENTITY,
        };
        Self {
            joints: vec![
                j("root", None, [0.0, 0.0, 0.0]),
                j("pelvis", Some(0), [0.0, 1.54, 0.0]),
                j("spine", Some(1), [0.0, 0.36, 0.04]),
                j("chest", Some(2), [0.0, 0.42, 0.06]),
                j("neck", Some(3), [0.0, 0.24, 0.08]),
                j("head", Some(4), [0.0, 0.20, 0.14]),
                j("shoulder_l", Some(3), [-0.34, 0.06, 0.0]),
                j("arm_l", Some(6), [-0.12, -0.08, 0.0]),
                j("forearm_l", Some(7), [-0.08, -0.76, -0.08]),
                j("shoulder_r", Some(3), [0.34, 0.06, 0.0]),
                j("arm_r", Some(9), [0.12, -0.08, 0.0]),
                j("forearm_r", Some(10), [0.08, -0.76, -0.08]),
                j("thigh_l", Some(1), [-0.22, -0.06, 0.0]),
                j("shin_l", Some(12), [-0.04, -0.72, 0.10]),
                j("thigh_r", Some(1), [0.22, -0.06, 0.0]),
                j("shin_r", Some(14), [0.04, -0.72, 0.10]),
                j("hand_l", Some(8), [0.04, -0.78, 0.24]),
                j("hand_r", Some(11), [-0.04, -0.78, 0.24]),
            ],
        }
    }

    /// Evaluates model-space bone transform matrices from per-joint local delta rotations.
    pub fn bone_matrices(&self, local_rotations: &[Quat]) -> Vec<Mat4> {
        let count = self.joints.len().min(Self::MAX_JOINTS);
        let mut out = Vec::with_capacity(count);
        for (i, joint) in self.joints.iter().enumerate().take(count) {
            let delta = local_rotations.get(i).copied().unwrap_or(Quat::IDENTITY);
            let rot = (joint.rest_rotation * delta).normalize();
            let local = Mat4::from_rotation_translation(rot, joint.rest_translation);
            let world = match joint.parent {
                Some(p) if p < i => out[p] * local,
                _ => local,
            };
            out.push(world);
        }
        out
    }
}

/// High-level procedural animation states.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimState {
    #[default]
    Idle,
    Walk,
    Crouch,
    Sprint,
    Strike,
    Stagger,
    TailorStitch,
}

/// Procedural animation clip descriptor.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AnimClip {
    pub state: AnimState,
    pub duration: f32,
    pub looping: bool,
}

impl AnimClip {
    /// Returns the default clip parameters for `state`.
    pub fn for_state(state: AnimState) -> Self {
        let (duration, looping) = match state {
            AnimState::Idle => (2.4, true),
            AnimState::Walk => (1.0, true),
            AnimState::Crouch => (1.6, true),
            AnimState::Sprint => (0.62, true),
            AnimState::Strike => (0.55, false),
            AnimState::Stagger => (0.68, false),
            AnimState::TailorStitch => (1.25, true),
        };
        Self {
            state,
            duration,
            looping,
        }
    }

    /// Deterministically samples local delta rotations for `joint_count` joints.
    pub fn sample_local_rotations(&self, joint_count: usize, time_secs: f32) -> Vec<Quat> {
        let mut rots = vec![Quat::IDENTITY; joint_count];
        let duration = self.duration.max(1e-4);
        let t = if self.looping {
            time_secs.rem_euclid(duration) / duration
        } else {
            (time_secs / duration).clamp(0.0, 1.0)
        };
        let phase = t * std::f32::consts::TAU;

        let set = |out: &mut [Quat], idx: usize, q: Quat| {
            if idx < out.len() {
                out[idx] = q.normalize();
            }
        };

        match self.state {
            AnimState::Idle => {
                let breath = phase.sin();
                set(&mut rots, 2, Quat::from_rotation_x(0.03 * breath));
                set(&mut rots, 3, Quat::from_rotation_x(-0.025 * breath));
                set(&mut rots, 5, Quat::from_rotation_y(0.08 * (phase * 0.5).sin()));
                set(&mut rots, 7, Quat::from_rotation_z(-0.05 + 0.02 * breath));
                set(&mut rots, 10, Quat::from_rotation_z(0.05 - 0.02 * breath));
            }
            AnimState::Walk => {
                let s = phase.sin();
                set(&mut rots, 2, Quat::from_rotation_x(0.06));
                set(&mut rots, 3, Quat::from_rotation_y(0.10 * s));
                set(&mut rots, 7, Quat::from_rotation_x(-0.42 * s));
                set(&mut rots, 8, Quat::from_rotation_x(-0.22));
                set(&mut rots, 10, Quat::from_rotation_x(0.42 * s));
                set(&mut rots, 11, Quat::from_rotation_x(-0.22));
                set(&mut rots, 12, Quat::from_rotation_x(0.48 * s));
                set(&mut rots, 13, Quat::from_rotation_x(0.35 * (-s).max(0.0)));
                set(&mut rots, 14, Quat::from_rotation_x(-0.48 * s));
                set(&mut rots, 15, Quat::from_rotation_x(0.35 * s.max(0.0)));
            }
            AnimState::Crouch => {
                let breath = phase.sin();
                set(&mut rots, 2, Quat::from_rotation_x(0.42 + 0.03 * breath));
                set(&mut rots, 3, Quat::from_rotation_x(0.12));
                set(&mut rots, 5, Quat::from_rotation_x(-0.38));
                set(&mut rots, 7, Quat::from_rotation_x(-0.35));
                set(&mut rots, 10, Quat::from_rotation_x(-0.35));
                set(&mut rots, 12, Quat::from_rotation_x(-0.78));
                set(&mut rots, 13, Quat::from_rotation_x(0.95));
                set(&mut rots, 14, Quat::from_rotation_x(-0.78));
                set(&mut rots, 15, Quat::from_rotation_x(0.95));
            }
            AnimState::Sprint => {
                let s = phase.sin();
                set(&mut rots, 2, Quat::from_rotation_x(0.28));
                set(&mut rots, 3, Quat::from_rotation_y(0.18 * s));
                set(&mut rots, 5, Quat::from_rotation_x(-0.18));
                set(&mut rots, 7, Quat::from_rotation_x(-0.92 * s));
                set(&mut rots, 8, Quat::from_rotation_x(-0.95));
                set(&mut rots, 10, Quat::from_rotation_x(0.92 * s));
                set(&mut rots, 11, Quat::from_rotation_x(-0.95));
                set(&mut rots, 12, Quat::from_rotation_x(0.90 * s));
                set(&mut rots, 13, Quat::from_rotation_x(0.75 * (-s).max(0.0)));
                set(&mut rots, 14, Quat::from_rotation_x(-0.90 * s));
                set(&mut rots, 15, Quat::from_rotation_x(0.75 * s.max(0.0)));
            }
            AnimState::Strike => {
                let swing = if t < 0.35 {
                    -(t / 0.35)
                } else {
                    let k = (t - 0.35) / 0.65;
                    -1.0 + 2.35 * k.min(1.0)
                };
                set(&mut rots, 2, Quat::from_rotation_y(-0.35 * swing));
                set(&mut rots, 3, Quat::from_rotation_x(0.22 * swing));
                set(&mut rots, 10, Quat::from_rotation_x(-1.35 * (1.0 - t) + 0.55 * t));
                set(&mut rots, 11, Quat::from_rotation_x(-0.45 * (1.0 - t)));
                set(&mut rots, 7, Quat::from_rotation_x(0.32 * swing));
            }
            AnimState::Stagger => {
                let env = (1.0 - t) * (1.0 - t);
                let recoil = (t * std::f32::consts::PI).sin();
                set(&mut rots, 2, Quat::from_rotation_x(-0.42 * recoil));
                set(&mut rots, 3, Quat::from_rotation_z(0.26 * env));
                set(&mut rots, 5, Quat::from_rotation_x(-0.22 * recoil));
                set(&mut rots, 7, Quat::from_rotation_z(-0.55 * env));
                set(&mut rots, 10, Quat::from_rotation_z(0.55 * env));
            }
            AnimState::TailorStitch => {
                let s = phase.sin();
                let jab = (phase * 2.0).sin().max(0.0);
                set(&mut rots, 2, Quat::from_rotation_x(0.14));
                set(&mut rots, 3, Quat::from_rotation_y(0.20 * s));
                set(&mut rots, 7, Quat::from_rotation_x(-0.55));
                set(&mut rots, 8, Quat::from_rotation_x(-0.62 + 0.14 * s));
                set(&mut rots, 10, Quat::from_rotation_x(-0.88 - 0.36 * jab));
                set(&mut rots, 11, Quat::from_rotation_z(-0.28 * s));
            }
        }
        rots
    }
}

/// Deterministic animation state machine with smooth quaternion slerp blending.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AnimStateMachine {
    pub current: AnimState,
    pub previous: AnimState,
    pub state_time: f32,
    pub blend_time: f32,
    pub blend_duration: f32,
}

impl Default for AnimStateMachine {
    fn default() -> Self {
        Self {
            current: AnimState::Idle,
            previous: AnimState::Idle,
            state_time: 0.0,
            blend_time: 0.0,
            blend_duration: 0.0,
        }
    }
}

impl AnimStateMachine {
    /// Transitions to `next`, blending over `blend_duration` seconds.
    pub fn transition_to(&mut self, next: AnimState, blend_duration: f32) {
        if next == self.current {
            return;
        }
        self.previous = self.current;
        self.current = next;
        self.state_time = 0.0;
        self.blend_time = 0.0;
        self.blend_duration = blend_duration.max(0.0);
    }

    /// Advances active clip and blend timers by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        self.state_time += dt;
        if self.blend_duration > 0.0 {
            self.blend_time = (self.blend_time + dt).min(self.blend_duration);
        }
    }

    /// Evaluates blended model-space bone matrices for `skeleton`.
    pub fn evaluate(&self, skeleton: &Skeleton) -> Vec<Mat4> {
        let count = skeleton.joints.len().min(Skeleton::MAX_JOINTS);
        let cur_clip = AnimClip::for_state(self.current);
        let cur_rots = cur_clip.sample_local_rotations(count, self.state_time);

        let alpha = if self.blend_duration <= 1e-5 {
            1.0
        } else {
            (self.blend_time / self.blend_duration).clamp(0.0, 1.0)
        };

        if alpha >= 1.0 || self.previous == self.current {
            return skeleton.bone_matrices(&cur_rots);
        }

        let prev_clip = AnimClip::for_state(self.previous);
        let prev_rots = prev_clip.sample_local_rotations(count, self.blend_time);
        let blended: Vec<Quat> = prev_rots
            .into_iter()
            .zip(cur_rots)
            .map(|(a, b)| a.slerp(b, alpha))
            .collect();
        skeleton.bone_matrices(&blended)
    }
}

// ---------------------------------------------------------------------------
// Game-Feel State (Hit-Stop, Trauma Shake, Sprint FOV Boost)
// ---------------------------------------------------------------------------

/// Per-frame camera and simulation time modifiers produced by [`GameFeelState`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct GameFeelOutput {
    pub hit_stop_active: bool,
    pub sim_time_scale: f32,
    pub camera_offset: Vec3,
    pub fov_offset_deg: f32,
}

/// Deterministic real-time hit-stop, damped harmonic camera shake, and sprint FOV state.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct GameFeelState {
    hit_stop_remaining: f32,
    trauma: f32,
    time_secs: f32,
    sprint_fov_blend: f32,
}

impl GameFeelState {
    /// Creates a neutral [`GameFeelState`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Triggers real-time hit-stop (`0.04..0.09s`) and optional camera trauma shake.
    pub fn trigger_impact(&mut self, power: f32, accessibility: &AccessibilityConfig) {
        let p = if power.is_finite() {
            power.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let stop_secs = 0.04 + 0.05 * p;
        self.hit_stop_remaining = self.hit_stop_remaining.max(stop_secs);
        if accessibility.screen_shake {
            self.trauma = (self.trauma + 0.35 + 0.65 * p).clamp(0.0, 1.0);
        } else {
            self.trauma = 0.0;
        }
    }

    /// Steps timers in real-time seconds and returns current game-feel output.
    pub fn step(&mut self, dt: f32, sprinting: bool) -> GameFeelOutput {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.time_secs += dt;

        let hit_stop_active = self.hit_stop_remaining > 1e-6;
        self.hit_stop_remaining = (self.hit_stop_remaining - dt).max(0.0);
        let sim_time_scale = if hit_stop_active { 0.0 } else { 1.0 };

        let shake = self.trauma * self.trauma;
        let camera_offset = if shake > 1e-6 {
            Vec3::new(
                (self.time_secs * 47.0).sin() * 0.12 * shake,
                (self.time_secs * 59.0 + 1.3).cos() * 0.09 * shake,
                (self.time_secs * 37.0 + 2.7).sin() * 0.04 * shake,
            )
        } else {
            Vec3::ZERO
        };
        self.trauma = (self.trauma - dt * 2.2).max(0.0);

        let target = if sprinting { 1.0 } else { 0.0 };
        let alpha = (dt * 8.0).min(1.0);
        self.sprint_fov_blend += (target - self.sprint_fov_blend) * alpha;
        let fov_offset_deg = self.sprint_fov_blend * 8.0;

        GameFeelOutput {
            hit_stop_active,
            sim_time_scale,
            camera_offset,
            fov_offset_deg,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expected_heights() -> BTreeMap<&'static str, f32> {
        BTreeMap::from([
            ("hero", 1.80),
            ("lamplighter", 1.80),
            ("watchman", 1.80),
            ("tailor_captain", 1.76),
            ("tailor_heavy", 1.92),
            ("quarantine_medic", 1.78),
            ("city_guard", 1.80),
            ("market_woman", 1.70),
            ("tram_driver", 1.79),
            ("teenager", 1.67),
            ("old_man", 1.67),
            ("village_trader", 1.79),
            ("barista", 1.75),
            ("waiter", 1.84),
            ("waitress", 1.74),
            ("cafe_friend", 1.88),
            ("office_worker", 1.80),
            ("student_girl", 1.72),
            ("builder", 1.86),
            ("mother", 1.74),
            ("child", 1.18),
            ("jogger_old", 1.74),
            ("drone", 0.92),
            ("stalker", 3.02),
            ("rift_wound", 3.85),
            ("market_stall", 2.45),
            ("siren_tower", 5.20),
            ("radio_post", 1.55),
        ])
    }

    #[test]
    fn glb_round_trip_and_inspect_all_builtin_assets() {
        let lib = ProceduralMeshLibrary::builtin();
        assert_eq!(lib.len(), 28);

        let expected = expected_heights();
        for (name, asset) in &lib {
            let exp_h = expected.get(name.as_str()).copied();
            assert!(exp_h.is_some(), "missing expected height for {name}");

            let bytes = encode_glb_bytes(asset).expect("encode_glb_bytes failed");
            assert_eq!(&bytes[0..4], b"glTF");
            assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
            let declared_len =
                u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            assert_eq!(declared_len, bytes.len(), "header length mismatch for {name}");

            // Verify JSON chunk padding uses 0x20 and BIN chunk padding uses 0x00.
            let json_len =
                u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            assert_eq!(&bytes[16..20], b"JSON");
            assert_eq!(json_len % 4, 0);
            let bin_header_off = 20 + json_len;
            let bin_len = u32::from_le_bytes(
                bytes[bin_header_off..bin_header_off + 4]
                    .try_into()
                    .unwrap(),
            ) as usize;
            assert_eq!(&bytes[bin_header_off + 4..bin_header_off + 8], b"BIN\0");
            assert_eq!(bin_len % 4, 0);
            assert_eq!(12 + 8 + json_len + 8 + bin_len, bytes.len());

            let decoded = load_glb_bytes(&bytes).expect("load_glb_bytes failed");
            assert_eq!(decoded.name, asset.name);
            assert_eq!(decoded.vertices.len(), asset.vertices.len());
            assert_eq!(decoded.indices.len(), asset.indices.len());
            assert_eq!(decoded.submeshes.len(), asset.submeshes.len());
            for (orig_s, dec_s) in asset.submeshes.iter().zip(&decoded.submeshes) {
                assert_eq!(orig_s.name, dec_s.name);
                assert_eq!(orig_s.material_id_offset, dec_s.material_id_offset);
                assert!(
                    (orig_s.ember_intensity - dec_s.ember_intensity).abs() < 1e-3,
                    "ember mismatch for {name}/{}: {} vs {}",
                    orig_s.name,
                    orig_s.ember_intensity,
                    dec_s.ember_intensity
                );
            }

            let report = inspect_glb(&decoded, exp_h);
            assert!(
                report.triangle_count > 0,
                "{name} should have non-empty triangles"
            );
            assert!(
                report.normals_valid,
                "{name} normals invalid: {:?}",
                report.issues
            );
            assert!(
                report.foot_min_y.abs() <= 0.01,
                "{name} foot_min_y {} should be ~0.0",
                report.foot_min_y
            );
            assert!(
                report.within_scale,
                "{name} height {} out of scale: {:?}",
                report.height_m, report.issues
            );
            assert!(report.issues.is_empty(), "{name} issues: {:?}", report.issues);
        }

        // Strict height envelope checks specified in Phase 2 contract.
        for name in ["hero", "lamplighter", "watchman", "tailor_captain", "quarantine_medic"] {
            let h = lib[name].height();
            assert!(
                (1.68..=1.98).contains(&h),
                "{name} height {h:.3} outside [1.68, 1.98]"
            );
        }
        let heavy_h = lib["tailor_heavy"].height();
        assert!(
            (1.80..=2.05).contains(&heavy_h),
            "tailor_heavy height {heavy_h:.3} outside [1.80, 2.05]"
        );
        let stalker_h = lib["stalker"].height();
        assert!(
            (2.85..=3.20).contains(&stalker_h),
            "stalker height {stalker_h:.3} outside [2.85, 3.20]"
        );
        let drone_h = lib["drone"].height();
        assert!(
            (0.80..=1.10).contains(&drone_h),
            "drone height {drone_h:.3} outside [0.80, 1.10]"
        );
    }

    #[test]
    fn style_a_ember_orange_discipline() {
        let lib = ProceduralMeshLibrary::builtin();
        let forbidden = [
            "watchman",
            "city_guard",
            "market_woman",
            "tram_driver",
            "teenager",
            "old_man",
            "village_trader",
            "barista",
            "waiter",
            "waitress",
            "cafe_friend",
            "office_worker",
            "student_girl",
            "builder",
            "mother",
            "child",
            "jogger_old",
            "quarantine_medic",
            "market_stall",
            "siren_tower",
            "radio_post",
        ];
        for name in forbidden {
            let asset = &lib[name];
            assert!(
                asset.submeshes.iter().all(|s| s.ember_intensity == 0.0),
                "{name} violates Style A: contains ember submesh"
            );
        }

        let required = [
            "hero",
            "lamplighter",
            "tailor_captain",
            "tailor_heavy",
            "drone",
            "stalker",
            "rift_wound",
        ];
        for name in required {
            let asset = &lib[name];
            assert!(
                asset.submeshes.iter().any(|s| s.ember_intensity > 0.0),
                "{name} should contain at least one ember submesh"
            );
        }
    }

    #[test]
    fn character_rigs_match_their_meshes() {
        let lib = ProceduralMeshLibrary::builtin();
        for name in [
            "hero",
            "lamplighter",
            "watchman",
            "city_guard",
            "market_woman",
            "tram_driver",
            "teenager",
            "old_man",
            "village_trader",
            "barista",
            "waiter",
            "waitress",
            "cafe_friend",
            "office_worker",
            "student_girl",
            "builder",
            "mother",
            "child",
            "jogger_old",
            "tailor_captain",
            "tailor_heavy",
            "quarantine_medic",
            "drone",
            "stalker",
        ] {
            let mesh = &lib[name];
            let rig = character_rig(name).expect("character rig");
            assert_eq!(rig.submesh_bones.len(), mesh.submeshes.len(), "{name}");
            assert!(mesh.triangle_count() <= 9_000, "{name}: {}", mesh.triangle_count());
            assert!(mesh.submeshes.len() <= 56, "{name}: {}", mesh.submeshes.len());
            // Every moving limb exists and overlaps its joint, so no gap opens when it bends.
            for bone in bone::UPPER_ARM
                .into_iter()
                .chain(bone::FOREARM)
                .chain(bone::HAND)
                .chain(bone::THIGH)
                .chain(bone::SHIN)
                .chain(bone::FOOT)
            {
                let near = rig.hull[bone]
                    .iter()
                    .map(|p| p.distance(rig.pivots[bone]))
                    .fold(f32::MAX, f32::min);
                assert!(near < 0.20, "{name} bone {bone} starts {near:.2} m from its joint");
            }
        }
        assert!(character_rig("market_stall").is_none());
        // The renderer hangs the lantern light on the first bright part of whoever the player is.
        for name in ["hero", "lamplighter"] {
            let part = lib[name].submeshes.iter().position(|s| s.ember_intensity >= 0.8);
            let bones = &character_rig(name).unwrap().submesh_bones;
            assert_eq!(part.map(|i| bones[i]), Some(bone::PROP[1]), "{name}");
        }
        // The animator relies on these two being the loose shards and the glowing tear.
        assert_eq!(lib["rift_wound"].submeshes.len(), 5);
        assert!(lib["rift_wound"].submeshes[4].ember_intensity > 0.0);
    }

    #[test]
    fn write_and_load_glb_file_roundtrip() {
        let lib = ProceduralMeshLibrary::builtin();
        let path = std::env::temp_dir()
            .join("uc_anim_unit_test")
            .join("tailor_captain.glb");
        write_glb(&lib["tailor_captain"], &path).expect("write_glb failed");
        let loaded = load_glb(&path).expect("load_glb failed");
        assert_eq!(loaded.name, "tailor_captain");
        assert_eq!(loaded.triangle_count(), lib["tailor_captain"].triangle_count());
        let _ = fs::remove_file(&path);
        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir(dir);
        }
    }

    #[test]
    fn skeleton_blending_and_determinism() {
        let humanoid = Skeleton::humanoid_default();
        let stalker = Skeleton::stalker_default();
        assert!(humanoid.joints.len() <= Skeleton::MAX_JOINTS);
        assert!(stalker.joints.len() <= Skeleton::MAX_JOINTS);

        let mut sm_a = AnimStateMachine::default();
        let mut sm_b = AnimStateMachine::default();
        let rest = sm_a.evaluate(&humanoid);
        assert_eq!(rest.len(), humanoid.joints.len());

        sm_a.transition_to(AnimState::Sprint, 0.25);
        sm_b.transition_to(AnimState::Sprint, 0.25);

        let start = sm_a.evaluate(&humanoid);
        sm_a.step(0.125);
        sm_b.step(0.125);
        let mid = sm_a.evaluate(&humanoid);
        assert_eq!(mid, sm_b.evaluate(&humanoid));

        sm_a.step(0.20);
        let end = sm_a.evaluate(&humanoid);
        assert_eq!(end.len(), humanoid.joints.len());
        assert!(
            mid[12] != start[12] && mid[12] != end[12],
            "thigh joint should blend smoothly between idle and sprint"
        );

        let stalker_mats = sm_a.evaluate(&stalker);
        assert_eq!(stalker_mats.len(), stalker.joints.len());
        let head_y = stalker_mats[5].w_axis.y;
        assert!(head_y > 2.0, "stalker head should sit well above 2m, got {head_y}");
    }

    #[test]
    fn game_feel_hit_stop_shake_and_sprint_fov() {
        let mut feel = GameFeelState::new();
        let shake_on = AccessibilityConfig {
            reduced_flash: false,
            screen_shake: true,
        };
        feel.trigger_impact(1.0, &shake_on);
        let out0 = feel.step(0.02, false);
        assert!(out0.hit_stop_active);
        assert_eq!(out0.sim_time_scale, 0.0);
        assert!(out0.camera_offset.length() > 0.0);

        for _ in 0..8 {
            let _ = feel.step(0.02, false);
        }
        let after = feel.step(0.02, false);
        assert!(!after.hit_stop_active);
        assert_eq!(after.sim_time_scale, 1.0);

        let mut no_shake = GameFeelState::new();
        let shake_off = AccessibilityConfig {
            reduced_flash: false,
            screen_shake: false,
        };
        no_shake.trigger_impact(1.0, &shake_off);
        let out_off = no_shake.step(0.02, false);
        assert!(out_off.hit_stop_active);
        assert_eq!(out_off.camera_offset, Vec3::ZERO);

        let mut sprint = GameFeelState::new();
        let mut last = GameFeelOutput::default();
        for _ in 0..120 {
            last = sprint.step(1.0 / 60.0, true);
        }
        assert!(
            (last.fov_offset_deg - 8.0).abs() < 0.05,
            "sprint fov offset {} should approach +8.0",
            last.fov_offset_deg
        );
    }
}
