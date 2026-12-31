//! Declarative `WorldSpec`, human/Stalker scale & reachability validator, and world instantiation.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uc_core::{Quat, RiftCategory, Vec3, WorldId, ZoneId};
use uc_destruct::{DestructibleSpec, DestructionJournal, SupportGraph};
use uc_ecs::{
    HidingSpot, NameTag, PlayerState, PointLight, PrimitiveMesh, SurfaceStyle, Transform3D,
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

/// Complete declarative description of a UniqueCore world or greybox slice.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WorldSpec {
    pub name: String,
    pub spawn_zone: ZoneId,
    pub objective_zone: ZoneId,
    pub player_spawn: Vec3,
    pub zones: Vec<ZoneSpec>,
    pub connectors: Vec<ZoneConnector>,
    pub static_boxes: Vec<StaticBoxSpec>,
    pub destructibles: Vec<DestructiblePlacement>,
    pub hiding_spots: Vec<HidingSpotSpec>,
    pub lights: Vec<PointLightSpec>,
    pub cameras: Vec<CameraBookmark>,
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
                errors.push(format!("connector references missing zone '{}'", conn.from.0));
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
        if spec.cameras.is_empty() {
            errors.push("world defines no camera bookmarks for visual verification".into());
        }

        // Check destructible support references.
        let dest_ids: BTreeSet<&str> =
            spec.destructibles.iter().map(|d| d.spec.id.as_str()).collect();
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
        let eid = world.spawn(Transform3D::from_translation(bx.center));
        world.names.insert(eid, NameTag(bx.name.clone()));
        world.meshes.insert(
            eid,
            PrimitiveMesh::Box {
                half_extents: bx.half_extents,
            },
        );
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
        world.styles.insert(
            eid,
            SurfaceStyle {
                base_color: dest.base_color,
                ember_intensity: dest.ember_intensity,
                material_id: dest.material_id,
            },
        );
        physics.add_static_box(dest.center, dest.half_extents);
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
