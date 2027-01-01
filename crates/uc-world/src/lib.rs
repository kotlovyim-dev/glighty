//! Declarative `WorldSpec`, human/Stalker scale & reachability validator, and world instantiation.

pub mod city;
mod story;

pub use story::{DoorSpec, FixtureSpec, PowerLine, StoreySpec};
pub use story::{GoalPoint, SceneShot, StoryStep, StoryTask, TaskDone};

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{
    AlertState, MonsterIntel, MonsterKind, NpcRole, Quat, RiftCategory, Vec3, WorldId, ZoneId,
};
use uc_destruct::{DestructibleSpec, DestructionJournal, SupportGraph};
use uc_ecs::{
    ExtractionGate, HidingSpot, MeshAssetRef, MonsterState, NameTag, NpcComponent, OilPool,
    PlayerState, PointLight, PrimitiveMesh, RiftPortalComponent, SurfaceStyle, Transform3D,
    Velocity, World,
};
use uc_physics::{PhysicsBackend, RapierPhysics};

pub const MIN_HUMAN_HEIGHT_M: f32 = 1.85;
pub const MIN_HUMAN_WIDTH_M: f32 = 0.75;
pub const RECOMMENDED_STALKER_HEIGHT_M: f32 = 3.10;

/// Macro gameplay zone inside a world's `ZoneGraph`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ZoneSpec {
    pub id: ZoneId,
    pub danger_tier: RiftCategory,
    pub has_stalker: bool,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl ZoneSpec {
    pub fn contains_point(&self, p: Vec3) -> bool {
        p.x >= self.bounds_min.x
            && p.x <= self.bounds_max.x
            && p.y >= self.bounds_min.y
            && p.y <= self.bounds_max.y
            && p.z >= self.bounds_min.z
            && p.z <= self.bounds_max.z
    }
}

/// Navigational edge connecting two zones with physical clearance checks.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ZoneConnector {
    pub from: ZoneId,
    pub to: ZoneId,
    pub width: f32,
    pub height: f32,
    pub kind: String,
    pub bidirectional: bool,
}

/// Static box geometry + collider + Ink & Ember surface styling.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StaticBoxSpec {
    pub name: String,
    pub center: Vec3,
    pub half_extents: Vec3,
    pub base_color: [f32; 3],
    pub ember_intensity: f32,
    pub material_id: u32,
    pub collidable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_asset: Option<String>,
    /// Turned around the vertical axis. Only for boxes nothing collides with (street surfaces).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub yaw: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// A door or shutter that moves when the siren sounds. `center` is its place when shut.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SirenGateSpec {
    pub name: String,
    pub center: Vec3,
    pub half_extents: Vec3,
    /// Where it goes when open, relative to `center`.
    pub open_offset: Vec3,
    /// `true`: open until the siren, then shut. `false`: shut until the siren.
    pub shuts_on_siren: bool,
}

/// Placement of a destructible prop/anchor in the world and `SupportGraph`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DestructiblePlacement {
    pub spec: DestructibleSpec,
    pub center: Vec3,
    pub half_extents: Vec3,
    pub base_color: [f32; 3],
    pub ember_intensity: f32,
    pub material_id: u32,
    pub supports: Vec<String>,
    #[serde(default)]
    pub blocks_nav: bool,
    #[serde(default)]
    pub crush_radius: f32,
    #[serde(default)]
    pub mesh_asset: Option<String>,
}

/// Monster spawn definition for Stage 1+ worlds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MonsterSpawnSpec {
    pub name: String,
    pub kind: MonsterKind,
    pub rift_power: RiftCategory,
    pub intel: MonsterIntel,
    pub position: Vec3,
    pub patrol_points: Vec<Vec3>,
    #[serde(default)]
    pub mesh_asset: Option<String>,
    /// Body size: 1.0 is the usual size of its kind. Small ones are also weaker.
    #[serde(default = "full_size", skip_serializing_if = "is_full_size")]
    pub scale: f32,
}

fn full_size() -> f32 {
    1.0
}

/// Named NPC spawn specification bound to a dialogue tree.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NpcSpawnSpec {
    pub name: String,
    pub role: NpcRole,
    pub dialogue_id: String,
    pub position: Vec3,
    pub facing_yaw: f32,
    #[serde(default)]
    pub mesh_asset: Option<String>,
    /// Runs to a shelter once the siren sounds and the player is out of the way.
    #[serde(default)]
    pub hides_from_siren: bool,
    #[serde(default, skip_serializing_if = "is_usual")]
    pub activity: uc_core::Activity,
    /// Points this person walks between in ordinary life, in a loop. Empty: stays put.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route: Vec<Vec3>,
}

/// Live Rift portal spawn specification inside a world zone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RiftPortalSpec {
    pub name: String,
    pub zone: ZoneId,
    pub category: RiftCategory,
    pub position: Vec3,
    pub radius: f32,
    pub max_escalation: f32,
    #[serde(default)]
    pub initially_active: bool,
    #[serde(default)]
    pub mesh_asset: Option<String>,
}

/// Flammable spilled oil pool placement.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OilPoolSpec {
    pub name: String,
    pub position: Vec3,
    pub radius: f32,
}

/// Extraction / exit gate trigger placement.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ExtractionGateSpec {
    pub name: String,
    pub position: Vec3,
    pub radius: f32,
}

/// Authored hiding spot linked to a valid zone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HidingSpotSpec {
    pub name: String,
    pub zone: ZoneId,
    pub position: Vec3,
    pub cover_radius: f32,
    pub shadow_factor: f32,
}

/// Dynamic point light placement (lanterns, oil fires, Rift tears).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PointLightSpec {
    pub name: String,
    pub position: Vec3,
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
}

/// Named pinned camera for automated LLM/CI screenshots.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CameraBookmark {
    pub name: String,
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_deg: f32,
}

/// Something the player can look at closely (E) for a short line of text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct InspectableSpec {
    /// Also recorded as the narrative fact `saw_<name>`.
    pub name: String,
    pub position: Vec3,
    pub radius: f32,
    pub text_key: String,
    /// Bells found here, once.
    #[serde(default)]
    pub bells: u32,
    /// Health restored here, once.
    #[serde(default)]
    pub heal: f32,
    /// A page to hold up and read: the key of its title, then one key per paragraph.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note: Vec<String>,
}

/// A box of space that means something to the story, such as "the chase starts here".
/// Several areas may share one `id`; being in any of them counts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AreaSpec {
    pub id: String,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl AreaSpec {
    /// Height is ignored: the streets are flat.
    pub fn contains_xz(&self, p: Vec3) -> bool {
        p.x >= self.bounds_min.x
            && p.x <= self.bounds_max.x
            && p.z >= self.bounds_min.z
            && p.z <= self.bounds_max.z
    }
}

/// A named point the story uses, such as a spawn point or a goal. An `id` may repeat;
/// the story then takes the one that suits the player's position.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MarkerSpec {
    pub id: String,
    pub position: Vec3,
}

/// Which world a level belongs to. It decides how walls, streets and props are drawn.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldTheme {
    /// The real world: a modern city fifty years into living with monster invasions.
    #[default]
    ModernCity,
    /// The Abyss: ancient fortresses and halls such as Kar-Velen.
    AncientAbyss,
}

/// Complete declarative description of a UniqueCore world or greybox slice.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WorldSpec {
    pub name: String,
    #[serde(default)]
    pub theme: WorldTheme,
    pub spawn_zone: ZoneId,
    pub objective_zone: ZoneId,
    pub player_spawn: Vec3,
    #[serde(default)]
    pub player_mesh_asset: Option<String>,
    pub zones: Vec<ZoneSpec>,
    pub connectors: Vec<ZoneConnector>,
    pub static_boxes: Vec<StaticBoxSpec>,
    pub destructibles: Vec<DestructiblePlacement>,
    pub hiding_spots: Vec<HidingSpotSpec>,
    pub lights: Vec<PointLightSpec>,
    pub cameras: Vec<CameraBookmark>,
    #[serde(default)]
    pub monsters: Vec<MonsterSpawnSpec>,
    #[serde(default)]
    pub oil_pools: Vec<OilPoolSpec>,
    #[serde(default)]
    pub extraction_gate: Option<ExtractionGateSpec>,
    #[serde(default)]
    pub npcs: Vec<NpcSpawnSpec>,
    #[serde(default)]
    pub rift_portals: Vec<RiftPortalSpec>,
    #[serde(default)]
    pub inspectables: Vec<InspectableSpec>,
    #[serde(default)]
    pub areas: Vec<AreaSpec>,
    #[serde(default)]
    pub markers: Vec<MarkerSpec>,
    #[serde(default)]
    pub siren_gates: Vec<SirenGateSpec>,
    /// The siren sounds by itself after this many seconds, wherever the player is.
    #[serde(default)]
    pub calm_limit_s: Option<f32>,
    /// Hinged doors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doors: Vec<DoorSpec>,
    /// Things to use with E.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<FixtureSpec>,
    /// Lamps that go on and off together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub power: Vec<PowerLine>,
    /// Floors above the ground and the stairs up to them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storeys: Vec<StoreySpec>,
    /// The guided opening, step by step. Empty: the level has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub story: Vec<StoryStep>,
    /// Play begins at this story step, as if the earlier ones had been done. For trying things out.
    #[serde(default, skip_serializing_if = "is_usual")]
    pub start_step: usize,
}

fn is_usual<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_full_size(scale: &f32) -> bool {
    *scale == full_size()
}

#[derive(Error, Debug)]
pub enum WorldLoadError {
    #[error("failed to read world file: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse world RON: {0}")]
    Ron(#[from] ron::error::SpannedError),
}

impl WorldSpec {
    pub fn from_ron_str(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src)
    }

    pub fn load_ron(path: &std::path::Path) -> Result<Self, WorldLoadError> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self::from_ron_str(&text)?)
    }

    pub fn in_area(&self, id: &str, pos: Vec3) -> bool {
        self.areas.iter().any(|a| a.id == id && a.contains_xz(pos))
    }

    /// Height of the floor here: 0 on the ground, more upstairs.
    pub fn floor_at(&self, pos: Vec3) -> f32 {
        let storey = self.storeys.iter().find(|s| s.contains(pos));
        storey.map_or(0.0, |s| s.floor_at(pos.z))
    }

    pub fn markers<'a>(&'a self, id: &'a str) -> impl Iterator<Item = Vec3> + 'a {
        self.markers
            .iter()
            .filter(move |m| m.id == id)
            .map(|m| m.position)
    }

    /// The marker `id` closest to `pos`, ignoring any nearer than `at_least`.
    pub fn nearest_marker(&self, id: &str, pos: Vec3, at_least: f32) -> Option<Vec3> {
        self.markers(id)
            .filter(|m| m.distance(pos) >= at_least)
            .min_by(|a, b| a.distance(pos).total_cmp(&b.distance(pos)))
    }
}

/// Output report produced by [`WorldValidator::validate`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ValidationReport {
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub struct WorldValidator;

impl WorldValidator {
    pub fn validate(spec: &WorldSpec) -> ValidationReport {
        let mut errors = Vec::new();
        let mut warnings = Vec::new();

        let zone_map: BTreeMap<&ZoneId, &ZoneSpec> =
            spec.zones.iter().map(|z| (&z.id, z)).collect();

        if spec.zones.is_empty() {
            errors.push("world defines no zones".into());
        }
        if !zone_map.contains_key(&spec.spawn_zone) {
            errors.push(format!("spawn_zone '{}' does not exist", spec.spawn_zone.0));
        }
        if !zone_map.contains_key(&spec.objective_zone) {
            errors.push(format!(
                "objective_zone '{}' does not exist",
                spec.objective_zone.0
            ));
        }
        if let Some(spawn_z) = zone_map.get(&spec.spawn_zone)
            && !spawn_z.contains_point(spec.player_spawn)
        {
            warnings.push(format!(
                "player_spawn {:?} lies outside spawn_zone '{}'",
                spec.player_spawn, spawn_z.id.0
            ));
        }

        // Build adjacency list and check human / Stalker clearances.
        let mut adj: BTreeMap<&ZoneId, Vec<&ZoneId>> = BTreeMap::new();
        for conn in &spec.connectors {
            let from_ok = zone_map.contains_key(&conn.from);
            let to_ok = zone_map.contains_key(&conn.to);
            if !from_ok {
                errors.push(format!(
                    "connector references missing zone '{}'",
                    conn.from.0
                ));
            }
            if !to_ok {
                errors.push(format!("connector references missing zone '{}'", conn.to.0));
            }
            if conn.height < MIN_HUMAN_HEIGHT_M {
                errors.push(format!(
                    "connector '{}' -> '{}' height {:.2}m < {:.2}m human clearance",
                    conn.from.0, conn.to.0, conn.height, MIN_HUMAN_HEIGHT_M
                ));
            }
            if conn.width < MIN_HUMAN_WIDTH_M {
                errors.push(format!(
                    "connector '{}' -> '{}' width {:.2}m < {:.2}m human clearance",
                    conn.from.0, conn.to.0, conn.width, MIN_HUMAN_WIDTH_M
                ));
            }
            let touches_stalker = zone_map.get(&conn.from).is_some_and(|z| z.has_stalker)
                || zone_map.get(&conn.to).is_some_and(|z| z.has_stalker);
            if touches_stalker && conn.height < RECOMMENDED_STALKER_HEIGHT_M {
                warnings.push(format!(
                    "connector '{}' -> '{}' height {:.2}m < {:.2}m recommended for 3m Stalker",
                    conn.from.0, conn.to.0, conn.height, RECOMMENDED_STALKER_HEIGHT_M
                ));
            }
            if from_ok && to_ok {
                adj.entry(&conn.from).or_default().push(&conn.to);
                if conn.bidirectional {
                    adj.entry(&conn.to).or_default().push(&conn.from);
                }
            }
        }

        // BFS reachability from spawn_zone to objective_zone.
        if zone_map.contains_key(&spec.spawn_zone) && zone_map.contains_key(&spec.objective_zone) {
            let mut visited: BTreeSet<&ZoneId> = BTreeSet::new();
            let mut queue: VecDeque<&ZoneId> = VecDeque::new();
            visited.insert(&spec.spawn_zone);
            queue.push_back(&spec.spawn_zone);
            while let Some(curr) = queue.pop_front() {
                if let Some(neighbors) = adj.get(curr) {
                    for &next in neighbors {
                        if visited.insert(next) {
                            queue.push_back(next);
                        }
                    }
                }
            }
            if !visited.contains(&spec.objective_zone) {
                errors.push(format!(
                    "objective_zone '{}' is unreachable from spawn_zone '{}'",
                    spec.objective_zone.0, spec.spawn_zone.0
                ));
            }
        }

        // Names key nav obstacles and removable bodies, so two alike would swallow each other.
        let mut names = BTreeSet::new();
        for name in (spec.static_boxes.iter().map(|b| &b.name))
            .chain(spec.siren_gates.iter().map(|g| &g.name))
            .chain(spec.destructibles.iter().map(|d| &d.spec.id))
        {
            if !names.insert(name) {
                errors.push(format!("two boxes are called '{name}'"));
            }
        }
        for bx in &spec.static_boxes {
            if bx.collidable && bx.yaw != 0.0 {
                errors.push(format!("solid box '{}' cannot be turned", bx.name));
            }
        }

        // Check hiding spots belong to valid zones.
        for hs in &spec.hiding_spots {
            match zone_map.get(&hs.zone) {
                None => errors.push(format!(
                    "hiding spot '{}' references missing zone '{}'",
                    hs.name, hs.zone.0
                )),
                Some(zone) if !zone.contains_point(hs.position) => warnings.push(format!(
                    "hiding spot '{}' position {:?} lies outside zone '{}'",
                    hs.name, hs.position, hs.zone.0
                )),
                _ => {}
            }
        }

        // Check camera bookmarks exist.
        for f in &spec.fixtures {
            let boxed = |n: &str| spec.static_boxes.iter().any(|b| b.name == n);
            let moved = f.moves.as_ref().map(|(name, _)| name);
            for name in f.takes.iter().chain(moved).filter(|n| !boxed(n)) {
                errors.push(format!("fixture '{}' needs the box '{name}'", f.name));
            }
            if let Some(d) = &f.opens
                && !spec.doors.iter().any(|x| x.name == *d)
            {
                errors.push(format!("fixture '{}' opens a missing door '{d}'", f.name));
            }
            if let Some(p) = &f.power
                && !spec.power.iter().any(|x| x.name == *p)
            {
                errors.push(format!("fixture '{}' feeds a missing line '{p}'", f.name));
            }
        }
        for name in spec.power.iter().flat_map(|p| &p.lights) {
            if !spec.lights.iter().any(|l| l.name == *name) {
                errors.push(format!("power line feeds a missing lamp '{name}'"));
            }
        }

        if spec.cameras.is_empty() {
            errors.push("world defines no camera bookmarks for visual verification".into());
        }

        // Check destructible support references.
        let dest_ids: BTreeSet<&str> = spec
            .destructibles
            .iter()
            .map(|d| d.spec.id.as_str())
            .collect();
        for d in &spec.destructibles {
            for target in &d.supports {
                if !dest_ids.contains(target.as_str()) {
                    errors.push(format!(
                        "destructible '{}' references missing support target '{}'",
                        d.spec.id, target
                    ));
                }
            }
        }

        // Check Rift portal zone references and bounds.
        for rift in &spec.rift_portals {
            match zone_map.get(&rift.zone) {
                None => errors.push(format!(
                    "rift portal '{}' references missing zone '{}'",
                    rift.name, rift.zone.0
                )),
                Some(zone) if !zone.contains_point(rift.position) => warnings.push(format!(
                    "rift portal '{}' position {:?} lies outside zone '{}'",
                    rift.name, rift.position, rift.zone.0
                )),
                _ => {}
            }
        }

        // Check NPC dialogue IDs are non-empty.
        for npc in &spec.npcs {
            if npc.dialogue_id.trim().is_empty() {
                errors.push(format!("npc '{}' has empty dialogue_id", npc.name));
            }
        }

        // Check inspectables can be reached and say something.
        for spot in &spec.inspectables {
            if spot.name.trim().is_empty() || spot.text_key.trim().is_empty() {
                errors.push(format!(
                    "inspectable '{}' has an empty name or text_key",
                    spot.name
                ));
            }
            if !spec.zones.iter().any(|z| z.contains_point(spot.position)) {
                warnings.push(format!(
                    "inspectable '{}' position {:?} lies outside every zone",
                    spot.name, spot.position
                ));
            }
        }

        ValidationReport {
            valid: errors.is_empty(),
            errors,
            warnings,
        }
    }
}

/// Instantiates a declarative [`WorldSpec`] into runtime ECS, physics, support graph, and journal.
pub fn instantiate_world(
    spec: &WorldSpec,
    world_id: WorldId,
) -> (World, RapierPhysics, SupportGraph, DestructionJournal) {
    let mut world = World::new(world_id);
    let mut physics = RapierPhysics::new();
    let mut support_graph = SupportGraph::new();
    let journal = DestructionJournal::new();

    for bx in &spec.static_boxes {
        let eid = world.spawn(Transform3D {
            position: bx.center,
            rotation: Quat::from_rotation_y(bx.yaw),
            scale: Vec3::ONE,
        });
        world.names.insert(eid, NameTag(bx.name.clone()));
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: bx.half_extents,
            },
        );
        if let Some(asset) = &bx.mesh_asset {
            world.mesh_assets.insert(eid, MeshAssetRef(asset.clone()));
        }
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: bx.base_color,
                ember_intensity: bx.ember_intensity,
                material_id: bx.material_id,
            },
        );
        if bx.collidable {
            physics.add_static_box(bx.center, bx.half_extents);
        }
    }

    for gate in &spec.siren_gates {
        let open = gate.shuts_on_siren;
        let offset = if open { gate.open_offset } else { Vec3::ZERO };
        let eid = world.spawn(Transform3D::from_translation(gate.center + offset));
        world.names.insert(eid, NameTag(gate.name.clone()));
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: gate.half_extents,
            },
        );
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: [0.24, 0.25, 0.27],
                ember_intensity: 0.0,
                material_id: 5,
            },
        );
        if !open {
            physics.add_removable_box(&gate.name, gate.center, gate.half_extents);
        }
    }

    for storey in &spec.storeys {
        let (center, half, turn) = storey.slab();
        physics.add_slope(center, half, turn);
    }
    for door in &spec.doors {
        let (center, half_extents) = door.closed_box();
        let eid = world.spawn(door.leaf(if door.open { 1.0 } else { 0.0 }));
        world.names.insert(eid, NameTag(door.name.clone()));
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: Vec3::new(door.width.abs() / 2.0, door.height / 2.0, 0.03),
            },
        );
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: [0.27, 0.27, 0.28],
                ember_intensity: 0.0,
                material_id: 13,
            },
        );
        if !door.open {
            physics.add_removable_box(&door.name, center, half_extents);
        }
    }

    for dest in &spec.destructibles {
        support_graph.insert_node(dest.spec.clone());
        let eid = world.spawn(Transform3D::from_translation(dest.center));
        world.names.insert(eid, NameTag(dest.spec.id.clone()));
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: dest.half_extents,
            },
        );
        if let Some(asset) = &dest.mesh_asset {
            world.mesh_assets.insert(eid, MeshAssetRef(asset.clone()));
        }
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: dest.base_color,
                ember_intensity: dest.ember_intensity,
                material_id: dest.material_id,
            },
        );
        physics.add_removable_box(&dest.spec.id, dest.center, dest.half_extents);
    }
    for dest in &spec.destructibles {
        for sup in &dest.supports {
            support_graph.add_support_edge(&dest.spec.id, sup);
        }
    }

    for hs in &spec.hiding_spots {
        let eid = world.spawn(Transform3D::from_translation(hs.position));
        world.names.insert(eid, NameTag(hs.name.clone()));
        world.hiding_spots.insert(
            eid,
            HidingSpot {
                cover_radius: hs.cover_radius,
                shadow_factor: hs.shadow_factor,
            },
        );
    }

    for light in &spec.lights {
        let eid = world.spawn(Transform3D::from_translation(light.position));
        world.names.insert(eid, NameTag(light.name.clone()));
        world.lights.insert(
            eid,
            PointLight {
                color: light.color,
                intensity: light.intensity,
                radius: light.radius,
            },
        );
    }

    for oil in &spec.oil_pools {
        let eid = world.spawn(Transform3D::from_translation(oil.position));
        world.names.insert(eid, NameTag(oil.name.clone()));
        world.oil_pools.insert(
            eid,
            OilPool {
                radius: oil.radius,
                ignited: false,
                burn_remaining: 0.0,
            },
        );
        world.meshes.insert(
            eid,
            PrimitiveMesh::Cylinder {
                radius: oil.radius,
                half_height: 0.03,
            },
        );
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: [0.06, 0.06, 0.07],
                ember_intensity: 0.0,
                material_id: 11,
            },
        );
    }

    if let Some(gate) = &spec.extraction_gate {
        let eid = world.spawn(Transform3D::from_translation(gate.position));
        world.names.insert(eid, NameTag(gate.name.clone()));
        world.extraction_gates.insert(
            eid,
            ExtractionGate {
                radius: gate.radius,
                open: false,
            },
        );
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: Vec3::new(1.5, 1.8, 0.18),
            },
        );
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: [0.18, 0.19, 0.21],
                ember_intensity: 0.45,
                material_id: 18,
            },
        );
    }

    for rift in &spec.rift_portals {
        let eid = world.spawn(Transform3D::from_translation(rift.position));
        world.names.insert(eid, NameTag(rift.name.clone()));
        world.rift_portals.insert(
            eid,
            RiftPortalComponent {
                category: rift.category,
                active: rift.initially_active,
                sealed: false,
                escalation_timer: 0.0,
                max_escalation: rift.max_escalation,
                radius: rift.radius,
            },
        );
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: Vec3::new(0.55, 1.85, 0.25),
            },
        );
        let asset = rift
            .mesh_asset
            .clone()
            .unwrap_or_else(|| "rift_wound".into());
        world.mesh_assets.insert(eid, MeshAssetRef(asset));
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: [0.05, 0.05, 0.06],
                ember_intensity: if rift.initially_active { 2.0 } else { 0.0 },
                material_id: 24,
            },
        );
        if rift.initially_active {
            let light_id = world.spawn(Transform3D::from_translation(
                rift.position + Vec3::new(0.0, 2.0, 0.0),
            ));
            world
                .names
                .insert(light_id, NameTag(format!("{}_light", rift.name)));
            world.lights.insert(
                light_id,
                PointLight {
                    color: [1.0, 0.32, 0.05],
                    intensity: 2.6,
                    radius: 13.0,
                },
            );
        }
    }

    for npc in &spec.npcs {
        let eid = world.spawn(Transform3D {
            position: npc.position,
            rotation: Quat::from_rotation_y(npc.facing_yaw),
            scale: Vec3::ONE,
        });
        world.names.insert(eid, NameTag(npc.name.clone()));
        world.npcs.insert(
            eid,
            NpcComponent {
                role: npc.role,
                dialogue_id: npc.dialogue_id.clone(),
                activity: npc.activity,
                talked: false,
            },
        );
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: Vec3::new(0.28, 0.90, 0.22),
            },
        );
        let asset = npc
            .mesh_asset
            .clone()
            .unwrap_or_else(|| npc.role.default_mesh_asset().into());
        world.mesh_assets.insert(eid, MeshAssetRef(asset));
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: [0.28, 0.29, 0.31],
                ember_intensity: 0.0,
                material_id: 22,
            },
        );
    }

    for m in &spec.monsters {
        let (half_extents, max_hp, base_color, core_ember) = match m.kind {
            MonsterKind::Drone => (Vec3::new(0.32, 0.45, 0.32), 30.0, [0.22, 0.22, 0.24], 0.9),
            MonsterKind::Stalker => (Vec3::new(0.38, 1.50, 0.28), 250.0, [0.14, 0.14, 0.16], 1.85),
        };
        let max_hp = max_hp * m.scale.powf(1.5);
        let eid = world.spawn(Transform3D {
            position: m.position,
            rotation: Quat::IDENTITY,
            scale: Vec3::splat(m.scale),
        });
        world.names.insert(eid, NameTag(m.name.clone()));
        world.velocities.insert(eid, Velocity::default());
        world.monsters.insert(
            eid,
            MonsterState {
                kind: m.kind,
                rift_power: m.rift_power,
                intel: m.intel,
                hp: max_hp,
                max_hp,
                alert: AlertState::Calm,
                suspicion: 0.0,
                facing_yaw: 0.0,
                last_known_pos: None,
                patrol_points: m.patrol_points.clone(),
                patrol_index: 0,
                stagger_timer: 0.0,
                burn_timer: 0.0,
                search_timer: 0.0,
                attack_cooldown: 0.0,
                alive: true,
                brain: Default::default(),
            },
        );
        world
            .meshes
            .insert(eid, PrimitiveMesh::Box { half_extents });
        if let Some(asset) = &m.mesh_asset {
            world.mesh_assets.insert(eid, MeshAssetRef(asset.clone()));
        }
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color,
                ember_intensity: 0.0,
                material_id: match m.kind {
                    MonsterKind::Drone => 16,
                    MonsterKind::Stalker => 7,
                },
            },
        );
        // Legacy greybox ember core marker only when no stylized multi-part mesh is assigned.
        if m.mesh_asset.is_none() {
            let core_id = world.spawn(Transform3D::from_translation(
                m.position + Vec3::new(0.0, half_extents.y * 1.15, half_extents.z + 0.05),
            ));
            world
                .names
                .insert(core_id, NameTag(format!("{}_core", m.name)));
            world.meshes.insert(
                core_id,
                PrimitiveMesh::Box {
                    half_extents: match m.kind {
                        MonsterKind::Drone => Vec3::new(0.08, 0.08, 0.05),
                        MonsterKind::Stalker => Vec3::new(0.12, 0.16, 0.06),
                    },
                },
            );
            world.styles.insert(
                core_id,
                SurfaceStyle {
                    base_color: [1.0, 0.35, 0.05],
                    ember_intensity: core_ember,
                    material_id: 8,
                },
            );
        }
    }

    // Spawn player avatar (1.8m tall silhouette, feet at `player_spawn`).
    let player_id = world.spawn(Transform3D {
        position: spec.player_spawn,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    world.names.insert(player_id, NameTag("player".into()));
    world.velocities.insert(player_id, Velocity::default());
    world.players.insert(player_id, PlayerState::default());
    world.meshes.insert(
        player_id,
        PrimitiveMesh::Box {
            half_extents: Vec3::new(0.28, 0.90, 0.22),
        },
    );
    if let Some(asset) = &spec.player_mesh_asset {
        world
            .mesh_assets
            .insert(player_id, MeshAssetRef(asset.clone()));
    }
    world.styles.insert(
        player_id,
        SurfaceStyle {
            base_color: [0.30, 0.30, 0.32],
            ember_intensity: 0.0,
            material_id: 20,
        },
    );

    (world, physics, support_graph, journal)
}
