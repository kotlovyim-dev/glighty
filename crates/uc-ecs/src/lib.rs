//! Lightweight, zero-unsafe, deterministic generational ECS for UniqueCore.
//! Uses `BTreeMap` storage so iteration order and `state_hash()` are bit-exact.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uc_core::{EntityId, RunSeed, Vec3, Quat, WorldId};

/// 3D spatial transform (right-handed Y-up, meters).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Transform3D {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform3D {
    pub fn from_translation(position: Vec3) -> Self {
        Self {
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Default for Transform3D {
    fn default() -> Self {
        Self::from_translation(Vec3::ZERO)
    }
}

/// Linear velocity in m/s.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Velocity(pub Vec3);

/// Core player movement & stealth state.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub stamina: f32,
    pub max_stamina: f32,
    pub crouching: bool,
    pub sprinting: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub lantern_lit: bool,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            stamina: 100.0,
            max_stamina: 100.0,
            crouching: false,
            sprinting: false,
            yaw: 0.0,
            pitch: -0.15,
            lantern_lit: true,
        }
    }
}

/// Primitive geometry descriptor for Phase 0 greybox rendering.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum PrimitiveMesh {
    Box { half_extents: Vec3 },
    Cylinder { radius: f32, half_height: f32 },
}

/// Ink & Ember surface styling metadata.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SurfaceStyle {
    /// Linear near-monochrome base color (RGB).
    pub base_color: [f32; 3],
    /// Ember-orange glow intensity (> 0 ONLY on fire, cores, Rifts, Gifts, Tailor stitches).
    pub ember_intensity: f32,
    /// Stable material identifier for outline edge detection.
    pub material_id: u32,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            base_color: [0.42, 0.43, 0.45],
            ember_intensity: 0.0,
            material_id: 1,
        }
    }
}

/// Cover volume usable for stealth hiding and observation.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct HidingSpot {
    pub cover_radius: f32,
    pub shadow_factor: f32,
}

/// Optional human-readable identifier for debugging and LLM inspection.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NameTag(pub String);

/// Point light component (e.g., brass lantern, oil fire, Rift tear).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
}

/// Per-tick deterministic player input snapshot.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct InputFrame {
    /// [strafe_x, forward_z] normalized or in [-1, 1].
    pub move_axis: [f32; 2],
    /// [delta_yaw, delta_pitch] in radians.
    pub look_delta: [f32; 2],
    pub sprint: bool,
    pub crouch: bool,
    pub toggle_lantern: bool,
}

/// Serializable replay log for bit-exact reproduction and regression tests.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ReplayLog {
    pub seed: RunSeed,
    pub frames: Vec<InputFrame>,
}

/// Generational deterministic world container.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct World {
    pub id: WorldId,
    generations: Vec<u32>,
    alive: Vec<bool>,
    free_indices: Vec<u32>,
    pub transforms: BTreeMap<EntityId, Transform3D>,
    pub velocities: BTreeMap<EntityId, Velocity>,
    pub players: BTreeMap<EntityId, PlayerState>,
    pub meshes: BTreeMap<EntityId, PrimitiveMesh>,
    pub styles: BTreeMap<EntityId, SurfaceStyle>,
    pub hiding_spots: BTreeMap<EntityId, HidingSpot>,
    pub names: BTreeMap<EntityId, NameTag>,
    pub lights: BTreeMap<EntityId, PointLight>,
}

impl World {
    pub fn new(id: WorldId) -> Self {
        Self {
            id,
            generations: Vec::new(),
            alive: Vec::new(),
            free_indices: Vec::new(),
            transforms: BTreeMap::new(),
            velocities: BTreeMap::new(),
            players: BTreeMap::new(),
            meshes: BTreeMap::new(),
            styles: BTreeMap::new(),
            hiding_spots: BTreeMap::new(),
            names: BTreeMap::new(),
            lights: BTreeMap::new(),
        }
    }

    pub fn spawn(&mut self, transform: Transform3D) -> EntityId {
        let index = if let Some(reused) = self.free_indices.pop() {
            reused
        } else {
            let idx = self.generations.len() as u32;
            self.generations.push(1);
            self.alive.push(false);
            idx
        };
        self.alive[index as usize] = true;
        let id = EntityId {
            world: self.id,
            index,
            generation: self.generations[index as usize],
        };
        self.transforms.insert(id, transform);
        id
    }

    pub fn despawn(&mut self, id: EntityId) -> bool {
        if !self.is_alive(id) {
            return false;
        }
        let idx = id.index as usize;
        self.alive[idx] = false;
        self.generations[idx] = self.generations[idx].wrapping_add(1);
        self.free_indices.push(id.index);
        self.transforms.remove(&id);
        self.velocities.remove(&id);
        self.players.remove(&id);
        self.meshes.remove(&id);
        self.styles.remove(&id);
        self.hiding_spots.remove(&id);
        self.names.remove(&id);
        self.lights.remove(&id);
        true
    }

    pub fn is_alive(&self, id: EntityId) -> bool {
        if id.world != self.id {
            return false;
        }
        let idx = id.index as usize;
        idx < self.alive.len() && self.alive[idx] && self.generations[idx] == id.generation
    }

    pub fn entity_count(&self) -> usize {
        self.transforms.len()
    }

    pub fn primary_player(&self) -> Option<EntityId> {
        self.players.keys().next().copied()
    }

    /// Re-tags all entities and slots into a new [`WorldId`] (used for Abyss snapshots).
    pub fn clone_as_world(&self, new_id: WorldId) -> Self {
        let remap = |eid: &EntityId| EntityId {
            world: new_id,
            index: eid.index,
            generation: eid.generation,
        };
        Self {
            id: new_id,
            generations: self.generations.clone(),
            alive: self.alive.clone(),
            free_indices: self.free_indices.clone(),
            transforms: self.transforms.iter().map(|(k, v)| (remap(k), *v)).collect(),
            velocities: self.velocities.iter().map(|(k, v)| (remap(k), *v)).collect(),
            players: self
                .players
                .iter()
                .map(|(k, v)| (remap(k), v.clone()))
                .collect(),
            meshes: self.meshes.iter().map(|(k, v)| (remap(k), *v)).collect(),
            styles: self.styles.iter().map(|(k, v)| (remap(k), *v)).collect(),
            hiding_spots: self
                .hiding_spots
                .iter()
                .map(|(k, v)| (remap(k), *v))
                .collect(),
            names: self
                .names
                .iter()
                .map(|(k, v)| (remap(k), v.clone()))
                .collect(),
            lights: self.lights.iter().map(|(k, v)| (remap(k), *v)).collect(),
        }
    }

    /// Deterministic FNV-1a 64-bit state hash across sorted entity transforms, velocities, and player state.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix_bytes = |hash: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *hash ^= b as u64;
                *hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        };
        let mix_f32 = |hash: &mut u64, v: f32| {
            let norm = if v == 0.0 { 0.0f32 } else { v };
            mix_bytes(hash, &norm.to_bits().to_le_bytes());
        };

        mix_bytes(&mut h, &self.id.0.to_le_bytes());
        for (eid, tf) in &self.transforms {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &eid.generation.to_le_bytes());
            for c in [tf.position.x, tf.position.y, tf.position.z] {
                mix_f32(&mut h, c);
            }
            for c in [tf.rotation.x, tf.rotation.y, tf.rotation.z, tf.rotation.w] {
                mix_f32(&mut h, c);
            }
            for c in [tf.scale.x, tf.scale.y, tf.scale.z] {
                mix_f32(&mut h, c);
            }
        }
        for (eid, vel) in &self.velocities {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            for c in [vel.0.x, vel.0.y, vel.0.z] {
                mix_f32(&mut h, c);
            }
        }
        for (eid, p) in &self.players {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_f32(&mut h, p.stamina);
            mix_f32(&mut h, p.max_stamina);
            mix_bytes(&mut h, &[p.crouching as u8, p.sprinting as u8, p.lantern_lit as u8]);
            mix_f32(&mut h, p.yaw);
            mix_f32(&mut h, p.pitch);
        }
        h
    }
}
