//! Lightweight, zero-unsafe, deterministic generational ECS for UniqueCore.
//! Uses `BTreeMap` storage so iteration order and `state_hash()` are bit-exact.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uc_core::{
    AlertState, EntityId, KillMethod, MonsterIntel, MonsterKind, NpcRole, Quat, RemnantSlot,
    RiftCategory, RunSeed, Vec3, WorldId,
};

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

fn default_health() -> f32 {
    100.0
}

fn default_bells() -> u32 {
    3
}

/// Core player movement, health, inventory & stealth state.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub stamina: f32,
    pub max_stamina: f32,
    pub crouching: bool,
    pub sprinting: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub lantern_lit: bool,
    #[serde(default = "default_health")]
    pub health: f32,
    #[serde(default = "default_health")]
    pub max_health: f32,
    #[serde(default = "default_bells")]
    pub bells_remaining: u32,
    #[serde(default)]
    pub hidden_factor: f32,
    #[serde(default)]
    pub observing_target: Option<EntityId>,
    #[serde(default)]
    pub strike_cooldown: f32,
    /// Anything but `Free` pins the player to a pose, for example at a café table.
    #[serde(default)]
    pub activity: uc_core::Activity,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            activity: uc_core::Activity::Free,
            stamina: 100.0,
            max_stamina: 100.0,
            crouching: false,
            sprinting: false,
            yaw: 0.0,
            pitch: -0.15,
            lantern_lit: true,
            health: 100.0,
            max_health: 100.0,
            bells_remaining: 3,
            hidden_factor: 0.0,
            observing_target: None,
            strike_cooldown: 0.0,
        }
    }
}

/// Full wind-up of a Drone's swing in seconds. `MonsterBrain::attack_windup` counts down from it.
pub const DRONE_ATTACK_WINDUP_S: f32 = 0.45;
/// Full wind-up of a Stalker's swing in seconds.
pub const STALKER_ATTACK_WINDUP_S: f32 = 0.65;

/// Short-term reactions of a monster: noticing, winding up, being hit, dying.
/// All timers are in seconds. Presentation code may read them; only `uc-ai` writes them.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct MonsterBrain {
    /// Not in play yet (waiting inside a closed Rift): cannot sense, move, or be hit.
    pub dormant: bool,
    /// Held in place by someone else's power (Tailor thread). Stays staggered until released.
    pub pinned: bool,
    /// Standing still and staring at what it just noticed, before it acts.
    pub reaction: f32,
    /// Counts down to the moment an attack lands. `> 0` means "wind-up, get out of reach".
    pub attack_windup: f32,
    /// Full length of the current wind-up, so `1 - attack_windup / attack_windup_total` is progress.
    pub attack_windup_total: f32,
    /// Recovery after a finished swing: it cannot move or turn yet.
    pub attack_recovery: f32,
    /// While `> 0` another strike cannot stagger it again.
    pub poise: f32,
    /// While `> 0` it is absorbed by a loud noise and does not look for the player.
    pub fixation: f32,
    /// While `> 0` it has lost the scent and will not pick it up again.
    pub scent_lost: f32,
    /// Pause at a patrol point.
    pub patrol_wait: f32,
    /// Multiplies chase speed; `0` counts as `1`.
    pub chase_speed_mult: f32,
    /// Push from the last hit, m/s.
    pub knockback: Vec3,
    /// Seconds since death. The body stays in place for `uc_ai::CORPSE_LINGER_S`.
    pub dead_for: f32,
}

/// Runtime monster state tracked deterministically in `World`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MonsterState {
    pub kind: MonsterKind,
    pub rift_power: RiftCategory,
    pub intel: MonsterIntel,
    pub hp: f32,
    pub max_hp: f32,
    pub alert: AlertState,
    pub suspicion: f32,
    pub facing_yaw: f32,
    pub last_known_pos: Option<Vec3>,
    pub patrol_points: Vec<Vec3>,
    pub patrol_index: usize,
    pub stagger_timer: f32,
    pub burn_timer: f32,
    pub search_timer: f32,
    pub attack_cooldown: f32,
    pub alive: bool,
    #[serde(default)]
    pub brain: MonsterBrain,
}

/// Flammable spilled oil pool component.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct OilPool {
    pub radius: f32,
    pub ignited: bool,
    pub burn_remaining: f32,
}

impl OilPool {
    /// `burn_remaining` of a pool that has burnt out and cannot be lit again.
    pub const SPENT: f32 = -1.0;

    pub fn spent(&self) -> bool {
        self.burn_remaining < 0.0
    }
}

/// Thrown acoustic decoy bell.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BellDecoy {
    pub velocity: Vec3,
    pub grounded: bool,
    pub active_timer: f32,
}

/// World pickup dropped when a monster dies and rolls a Remnant.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RemnantPickup {
    pub item_id: String,
    pub slot: RemnantSlot,
    pub power: f32,
    pub trait_slots: u8,
    pub has_unique_trait: bool,
    pub affix_tag: String,
    pub kill_method: KillMethod,
    pub collected: bool,
}

/// Stage extraction / exit gate trigger.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ExtractionGate {
    pub radius: f32,
    pub open: bool,
}

/// Primitive geometry descriptor for Phase 0/1 greybox rendering.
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

/// Optional named mesh asset override (falls back to `PrimitiveMesh` if unset).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MeshAssetRef(pub String);

/// Non-player character component with dialogue tree binding.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NpcComponent {
    pub role: NpcRole,
    pub dialogue_id: String,
    pub talked: bool,
    #[serde(default)]
    pub activity: uc_core::Activity,
}

/// Live Rift portal state capable of escalating into an Abyss snapshot.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct RiftPortalComponent {
    pub category: RiftCategory,
    pub active: bool,
    pub sealed: bool,
    pub escalation_timer: f32,
    pub max_escalation: f32,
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
    #[serde(default)]
    pub throw_bell: bool,
    #[serde(default)]
    pub interact: bool,
    #[serde(default)]
    pub observe: bool,
    #[serde(default)]
    pub strike: bool,
    #[serde(default)]
    pub restart: bool,
    #[serde(default)]
    pub toggle_locale: bool,
    #[serde(default)]
    pub dialogue_choice: Option<u8>,
    /// Held down to skip a cinematic moment.
    #[serde(default)]
    pub skip_scene: bool,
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
    pub monsters: BTreeMap<EntityId, MonsterState>,
    pub oil_pools: BTreeMap<EntityId, OilPool>,
    pub bell_decoys: BTreeMap<EntityId, BellDecoy>,
    pub remnant_pickups: BTreeMap<EntityId, RemnantPickup>,
    pub extraction_gates: BTreeMap<EntityId, ExtractionGate>,
    pub meshes: BTreeMap<EntityId, PrimitiveMesh>,
    #[serde(default)]
    pub mesh_assets: BTreeMap<EntityId, MeshAssetRef>,
    #[serde(default)]
    pub npcs: BTreeMap<EntityId, NpcComponent>,
    #[serde(default)]
    pub rift_portals: BTreeMap<EntityId, RiftPortalComponent>,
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
            monsters: BTreeMap::new(),
            oil_pools: BTreeMap::new(),
            bell_decoys: BTreeMap::new(),
            remnant_pickups: BTreeMap::new(),
            extraction_gates: BTreeMap::new(),
            meshes: BTreeMap::new(),
            mesh_assets: BTreeMap::new(),
            npcs: BTreeMap::new(),
            rift_portals: BTreeMap::new(),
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
        self.monsters.remove(&id);
        self.oil_pools.remove(&id);
        self.bell_decoys.remove(&id);
        self.remnant_pickups.remove(&id);
        self.extraction_gates.remove(&id);
        self.meshes.remove(&id);
        self.mesh_assets.remove(&id);
        self.npcs.remove(&id);
        self.rift_portals.remove(&id);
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
            transforms: self
                .transforms
                .iter()
                .map(|(k, v)| (remap(k), *v))
                .collect(),
            velocities: self
                .velocities
                .iter()
                .map(|(k, v)| (remap(k), *v))
                .collect(),
            players: self
                .players
                .iter()
                .map(|(k, v)| {
                    let mut p = v.clone();
                    p.observing_target = p.observing_target.map(|t| remap(&t));
                    (remap(k), p)
                })
                .collect(),
            monsters: self
                .monsters
                .iter()
                .map(|(k, v)| (remap(k), v.clone()))
                .collect(),
            oil_pools: self.oil_pools.iter().map(|(k, v)| (remap(k), *v)).collect(),
            bell_decoys: self
                .bell_decoys
                .iter()
                .map(|(k, v)| (remap(k), *v))
                .collect(),
            remnant_pickups: self
                .remnant_pickups
                .iter()
                .map(|(k, v)| (remap(k), v.clone()))
                .collect(),
            extraction_gates: self
                .extraction_gates
                .iter()
                .map(|(k, v)| (remap(k), *v))
                .collect(),
            meshes: self.meshes.iter().map(|(k, v)| (remap(k), *v)).collect(),
            mesh_assets: self
                .mesh_assets
                .iter()
                .map(|(k, v)| (remap(k), v.clone()))
                .collect(),
            npcs: self
                .npcs
                .iter()
                .map(|(k, v)| (remap(k), v.clone()))
                .collect(),
            rift_portals: self
                .rift_portals
                .iter()
                .map(|(k, v)| (remap(k), *v))
                .collect(),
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

    /// Deterministic FNV-1a 64-bit state hash across sorted entity components.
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
            mix_bytes(
                &mut h,
                &[
                    p.crouching as u8,
                    p.sprinting as u8,
                    p.lantern_lit as u8,
                    p.activity as u8,
                ],
            );
            mix_f32(&mut h, p.yaw);
            mix_f32(&mut h, p.pitch);
            mix_f32(&mut h, p.health);
            mix_f32(&mut h, p.max_health);
            mix_bytes(&mut h, &p.bells_remaining.to_le_bytes());
            mix_f32(&mut h, p.hidden_factor);
            mix_f32(&mut h, p.strike_cooldown);
        }
        for (eid, m) in &self.monsters {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &[m.kind as u8, m.alert as u8, m.alive as u8]);
            mix_f32(&mut h, m.hp);
            mix_f32(&mut h, m.suspicion);
            mix_f32(&mut h, m.facing_yaw);
            mix_bytes(&mut h, &(m.patrol_index as u32).to_le_bytes());
            mix_f32(&mut h, m.stagger_timer);
            mix_f32(&mut h, m.burn_timer);
            mix_f32(&mut h, m.search_timer);
            mix_f32(&mut h, m.attack_cooldown);
            mix_bytes(&mut h, &[m.last_known_pos.is_some() as u8]);
            let lkp = m.last_known_pos.unwrap_or(Vec3::ZERO);
            let b = &m.brain;
            mix_bytes(&mut h, &[b.dormant as u8, b.pinned as u8]);
            for v in [
                lkp.x,
                lkp.y,
                lkp.z,
                b.reaction,
                b.attack_windup,
                b.attack_windup_total,
                b.attack_recovery,
                b.poise,
                b.fixation,
                b.scent_lost,
                b.patrol_wait,
                b.chase_speed_mult,
                b.knockback.x,
                b.knockback.y,
                b.knockback.z,
                b.dead_for,
            ] {
                mix_f32(&mut h, v);
            }
        }
        for (eid, o) in &self.oil_pools {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &[o.ignited as u8]);
            mix_f32(&mut h, o.burn_remaining);
        }
        for (eid, b) in &self.bell_decoys {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &[b.grounded as u8]);
            mix_f32(&mut h, b.active_timer);
            for c in [b.velocity.x, b.velocity.y, b.velocity.z] {
                mix_f32(&mut h, c);
            }
        }
        for (eid, r) in &self.remnant_pickups {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &[r.collected as u8]);
            mix_f32(&mut h, r.power);
        }
        for (eid, g) in &self.extraction_gates {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &[g.open as u8]);
        }
        for (eid, ma) in &self.mesh_assets {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, ma.0.as_bytes());
        }
        for (eid, npc) in &self.npcs {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(&mut h, &[npc.role as u8, npc.talked as u8, npc.activity as u8]);
            mix_bytes(&mut h, npc.dialogue_id.as_bytes());
        }
        for (eid, rift) in &self.rift_portals {
            mix_bytes(&mut h, &eid.index.to_le_bytes());
            mix_bytes(
                &mut h,
                &[rift.category as u8, rift.active as u8, rift.sealed as u8],
            );
            mix_f32(&mut h, rift.escalation_timer);
        }
        h
    }
}
