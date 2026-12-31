//! Structural integrity, cycle-safe cascading `SupportGraph`, and persistent `DestructionJournal`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use uc_core::{KillMethod, Vec3};

/// Material classification governing monster smash thresholds and trap interactions.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MaterialClass {
    Wood,
    BrittleStone,
    RustedIron,
    Chain,
    RopeAnchor,
    OilBarrel,
}

/// Source tagged on every collapse event so loot/verdict systems know how a kill happened.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CausalSource {
    PlayerTrap,
    Fire,
    MonsterSmash,
    Gravity,
}

impl CausalSource {
    pub fn to_kill_method(self) -> KillMethod {
        match self {
            CausalSource::PlayerTrap => KillMethod::TrapCombo,
            CausalSource::Fire => KillMethod::Fire,
            CausalSource::MonsterSmash => KillMethod::Direct,
            CausalSource::Gravity => KillMethod::FallOrCrush,
        }
    }
}

/// Blueprint specification for a destructible prop or structural anchor.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DestructibleSpec {
    pub id: String,
    pub material: MaterialClass,
    pub structural_hp: f32,
    pub impulse_threshold: f32,
    pub flammability: f32,
}

/// Emitted whenever a node breaks directly or collapses from losing its support.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CollapseEvent {
    pub node_id: String,
    pub material: MaterialClass,
    pub cause: CausalSource,
    pub cascaded_from: Option<String>,
}

/// Persistent log of destroyed nodes for save/load and Abyssal zone snapshots.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DestructionJournal {
    pub events: Vec<CollapseEvent>,
    broken_ids: BTreeSet<String>,
}

impl DestructionJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, event: CollapseEvent) {
        self.broken_ids.insert(event.node_id.clone());
        self.events.push(event);
    }

    pub fn is_broken(&self, id: &str) -> bool {
        self.broken_ids.contains(id)
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct SupportNode {
    spec: DestructibleSpec,
    remaining_hp: f32,
    broken: bool,
    /// Nodes that collapse when this node breaks.
    supports: BTreeSet<String>,
}

/// Directed load-bearing dependency graph (`supporter -> supported`).
/// Handles cycles safely via explicit `broken` checks and a visited set.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SupportGraph {
    nodes: BTreeMap<String, SupportNode>,
}

impl SupportGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_node(&mut self, spec: DestructibleSpec) {
        let hp = spec.structural_hp.max(0.0);
        let id = spec.id.clone();
        self.nodes.insert(
            id,
            SupportNode {
                spec,
                remaining_hp: hp,
                broken: false,
                supports: BTreeSet::new(),
            },
        );
    }

    /// Declares that `supporter` holds up `supported`. Breaking `supporter` cascades to `supported`.
    pub fn add_support_edge(&mut self, supporter: &str, supported: &str) -> bool {
        if !self.nodes.contains_key(supporter) || !self.nodes.contains_key(supported) {
            return false;
        }
        if let Some(node) = self.nodes.get_mut(supporter) {
            node.supports.insert(supported.to_string());
            true
        } else {
            false
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_broken(&self, id: &str) -> bool {
        self.nodes.get(id).is_some_and(|n| n.broken)
    }

    pub fn spec(&self, id: &str) -> Option<&DestructibleSpec> {
        self.nodes.get(id).map(|n| &n.spec)
    }

    /// Applies damage to `id`. If HP reaches 0, triggers a deterministic BFS cascade.
    pub fn apply_damage(
        &mut self,
        id: &str,
        damage: f32,
        cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        let should_break = match self.nodes.get_mut(id) {
            Some(node) if !node.broken => {
                node.remaining_hp = (node.remaining_hp - damage.max(0.0)).max(0.0);
                node.remaining_hp == 0.0
            }
            _ => return Vec::new(),
        };
        if should_break {
            self.cascade_break(id, cause, journal)
        } else {
            Vec::new()
        }
    }

    /// Immediately severs/breaks `id` (e.g., cutting a rope anchor) and cascades deterministically.
    pub fn sever_node(
        &mut self,
        id: &str,
        cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        match self.nodes.get(id) {
            Some(node) if !node.broken => self.cascade_break(id, cause, journal),
            _ => Vec::new(),
        }
    }

    fn cascade_break(
        &mut self,
        root_id: &str,
        root_cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        let mut emitted = Vec::new();
        let mut queue: VecDeque<(String, CausalSource, Option<String>)> = VecDeque::new();
        let mut queued: BTreeSet<String> = BTreeSet::new();

        queue.push_back((root_id.to_string(), root_cause, None));
        queued.insert(root_id.to_string());

        while let Some((current_id, cause, cascaded_from)) = queue.pop_front() {
            let (material, dependents) = match self.nodes.get_mut(&current_id) {
                Some(node) if !node.broken => {
                    node.remaining_hp = 0.0;
                    node.broken = true;
                    let deps: Vec<String> = node.supports.iter().cloned().collect();
                    (node.spec.material, deps)
                }
                _ => continue,
            };

            let ev = CollapseEvent {
                node_id: current_id.clone(),
                material,
                cause,
                cascaded_from,
            };
            journal.record(ev.clone());
            emitted.push(ev);

            for dep in dependents {
                if queued.insert(dep.clone()) {
                    queue.push_back((dep, CausalSource::Gravity, Some(current_id.clone())));
                }
            }
        }
        emitted
    }
}

const FIRE_BASE_DPS: f32 = 15.0;
const FIRE_SPREAD_RADIUS: f32 = 2.5;
const DEBRIS_GRAVITY: f32 = 9.81;
const DEBRIS_RESTITUTION: f32 = 0.25;
const DEBRIS_GROUND_FRICTION: f32 = 0.72;
const DEBRIS_CHUNKS_PER_COLLAPSE: usize = 4;

/// Physical debris piece emitted by collapsed props, subject to pooling and sleeping.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DebrisChunk {
    pub position: Vec3,
    pub velocity: Vec3,
    pub half_extents: Vec3,
    pub age_s: f32,
    pub sleeping: bool,
}

/// Pending crush hazard emitted when a load-bearing or suspended node collapses.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PendingCrush {
    pub node_id: String,
    pub center: Vec3,
    pub radius: f32,
    pub cause: CausalSource,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct SpatialInfo {
    center: Vec3,
    half_extents: Vec3,
    crush_radius: f32,
}

/// Deterministic runtime tracking spatial metadata, fire propagation, crush hazards,
/// and a bounded debris pool for a [`SupportGraph`].
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DestructionRuntime {
    max_active_debris: usize,
    sleep_after_s: f32,
    spatial: BTreeMap<String, SpatialInfo>,
    burning: BTreeMap<String, f32>,
    debris: Vec<DebrisChunk>,
    pending_crushes: Vec<PendingCrush>,
}

impl Default for DestructionRuntime {
    fn default() -> Self {
        Self::new(64, 2.5)
    }
}

impl DestructionRuntime {
    pub fn new(max_active_debris: usize, sleep_after_s: f32) -> Self {
        Self {
            max_active_debris,
            sleep_after_s: sleep_after_s.max(0.0),
            spatial: BTreeMap::new(),
            burning: BTreeMap::new(),
            debris: Vec::new(),
            pending_crushes: Vec::new(),
        }
    }

    pub fn register_spatial(
        &mut self,
        id: &str,
        center: Vec3,
        half_extents: Vec3,
        crush_radius: f32,
    ) {
        self.spatial.insert(
            id.to_string(),
            SpatialInfo {
                center,
                half_extents: half_extents.max(Vec3::ZERO),
                crush_radius: crush_radius.max(0.0),
            },
        );
    }

    pub fn node_center(&self, id: &str) -> Option<Vec3> {
        self.spatial.get(id).map(|info| info.center)
    }

    /// Breaks `id` if it is unbroken and `impulse >= spec.impulse_threshold`.
    pub fn try_smash(
        &mut self,
        graph: &mut SupportGraph,
        id: &str,
        impulse: f32,
        cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        let can_break = graph
            .spec(id)
            .is_some_and(|spec| !graph.is_broken(id) && impulse >= spec.impulse_threshold);
        if !can_break {
            return Vec::new();
        }
        self.sever_and_record(graph, id, cause, journal)
    }

    /// Immediately severs `id`, records cascaded debris and crush hazards, and returns collapse events.
    pub fn sever_and_record(
        &mut self,
        graph: &mut SupportGraph,
        id: &str,
        cause: CausalSource,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        let events = graph.sever_node(id, cause, journal);
        self.record_collapses(&events);
        events
    }

    /// Ignites all unbroken flammable nodes whose spatial center is within `radius` of `origin`.
    pub fn ignite_near(&mut self, graph: &SupportGraph, origin: Vec3, radius: f32) {
        if radius < 0.0 {
            return;
        }
        let radius_sq = radius * radius;
        for (id, info) in &self.spatial {
            if info.center.distance_squared(origin) > radius_sq || graph.is_broken(id) {
                continue;
            }
            if graph.spec(id).is_some_and(|spec| spec.flammability > 0.0) {
                self.burning.entry(id.clone()).or_insert(0.0);
            }
        }
    }

    /// Advances fire damage on burning nodes, spreads fire within `2.5` m on collapse,
    /// and emits debris and crush hazards for collapsed nodes.
    pub fn step_fire(
        &mut self,
        graph: &mut SupportGraph,
        dt: f32,
        journal: &mut DestructionJournal,
    ) -> Vec<CollapseEvent> {
        if dt <= 0.0 {
            return Vec::new();
        }

        let burning_ids: Vec<String> = self.burning.keys().cloned().collect();
        let mut emitted = Vec::new();

        for id in burning_ids {
            if !self.burning.contains_key(&id) {
                continue;
            }
            if graph.is_broken(&id) {
                self.burning.remove(&id);
                continue;
            }
            let Some(flammability) = graph
                .spec(&id)
                .map(|s| s.flammability)
                .filter(|&f| f > 0.0)
            else {
                self.burning.remove(&id);
                continue;
            };

            let damage = FIRE_BASE_DPS * flammability * dt;
            let events = graph.apply_damage(&id, damage, CausalSource::Fire, journal);
            if events.is_empty() {
                if let Some(elapsed) = self.burning.get_mut(&id) {
                    *elapsed += dt;
                }
            } else {
                self.record_collapses(&events);
                for ev in &events {
                    if let Some(center) = self.node_center(&ev.node_id) {
                        self.ignite_near(graph, center, FIRE_SPREAD_RADIUS);
                    }
                }
                emitted.extend(events);
            }
        }

        emitted
    }

    /// Integrates active debris under gravity, bounces on `y = half_extents.y`, sleeps aged chunks,
    /// and enforces the `max_active_debris` cap on non-sleeping chunks.
    pub fn step_debris(&mut self, dt: f32) {
        if dt > 0.0 {
            for chunk in &mut self.debris {
                if chunk.sleeping {
                    continue;
                }
                chunk.age_s += dt;
                chunk.velocity.y -= DEBRIS_GRAVITY * dt;
                chunk.position += chunk.velocity * dt;

                let floor_y = chunk.half_extents.y;
                if chunk.position.y <= floor_y {
                    chunk.position.y = floor_y;
                    if chunk.velocity.y < -0.5 {
                        chunk.velocity.y = -chunk.velocity.y * DEBRIS_RESTITUTION;
                        chunk.velocity.x *= DEBRIS_GROUND_FRICTION;
                        chunk.velocity.z *= DEBRIS_GROUND_FRICTION;
                    } else {
                        chunk.velocity = Vec3::ZERO;
                    }
                }

                if chunk.age_s >= self.sleep_after_s {
                    chunk.sleeping = true;
                    chunk.velocity = Vec3::ZERO;
                    chunk.position.y = chunk.position.y.max(floor_y);
                }
            }
        }

        self.enforce_active_debris_cap();
    }

    pub fn drain_pending_crushes(&mut self) -> Vec<PendingCrush> {
        std::mem::take(&mut self.pending_crushes)
    }

    pub fn debris(&self) -> &[DebrisChunk] {
        &self.debris
    }

    pub fn is_burning(&self, id: &str) -> bool {
        self.burning.contains_key(id)
    }

    fn record_collapses(&mut self, events: &[CollapseEvent]) {
        for ev in events {
            self.burning.remove(&ev.node_id);
            let Some(info) = self.spatial.get(&ev.node_id).cloned() else {
                continue;
            };
            if info.crush_radius > 0.0 {
                self.pending_crushes.push(PendingCrush {
                    node_id: ev.node_id.clone(),
                    center: info.center,
                    radius: info.crush_radius,
                    cause: ev.cause,
                });
            }
            self.spawn_debris_for(&ev.node_id, &info);
        }
        self.enforce_active_debris_cap();
    }

    fn spawn_debris_for(&mut self, node_id: &str, info: &SpatialInfo) {
        let seed = fnv1a_64(node_id.as_bytes());
        let chunk_half = (info.half_extents * 0.35).max(Vec3::splat(0.1));
        for i in 0..DEBRIS_CHUNKS_PER_COLLAPSE {
            let angle = (i as f32) * (std::f32::consts::TAU / DEBRIS_CHUNKS_PER_COLLAPSE as f32)
                + ((seed & 0xff) as f32 / 255.0) * 0.8;
            let dir_x = angle.cos();
            let dir_z = angle.sin();
            let speed_scale = 1.2 + (((seed >> (8 + i * 4)) & 0x0f) as f32 / 15.0) * 1.4;
            let lift = 1.6 + (((seed >> (24 + i * 4)) & 0x0f) as f32 / 15.0) * 1.4;
            let mut position = info.center
                + Vec3::new(
                    dir_x * info.half_extents.x * 0.3,
                    0.1 * (i as f32),
                    dir_z * info.half_extents.z * 0.3,
                );
            position.y = position.y.max(chunk_half.y);

            self.debris.push(DebrisChunk {
                position,
                velocity: Vec3::new(dir_x * speed_scale, lift, dir_z * speed_scale),
                half_extents: chunk_half,
                age_s: 0.0,
                sleeping: false,
            });
        }
    }

    fn enforce_active_debris_cap(&mut self) {
        let mut active = self.debris.iter().filter(|c| !c.sleeping).count();
        if active <= self.max_active_debris {
            return;
        }
        for chunk in &mut self.debris {
            if active <= self.max_active_debris {
                break;
            }
            if !chunk.sleeping {
                chunk.sleeping = true;
                chunk.velocity = Vec3::ZERO;
                chunk.position.y = chunk.position.y.max(chunk.half_extents.y);
                active -= 1;
            }
        }
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(
        id: &str,
        material: MaterialClass,
        hp: f32,
        impulse_threshold: f32,
        flammability: f32,
    ) -> DestructibleSpec {
        DestructibleSpec {
            id: id.to_string(),
            material,
            structural_hp: hp,
            impulse_threshold,
            flammability,
        }
    }

    #[test]
    fn drone_impulse_bounces_off_barricade_while_stalker_smashes_it() {
        let mut graph = SupportGraph::new();
        graph.insert_node(spec("barricade_01", MaterialClass::Wood, 15.0, 8.0, 0.85));
        let mut rt = DestructionRuntime::default();
        rt.register_spatial(
            "barricade_01",
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(1.0, 1.0, 0.2),
            0.0,
        );
        let mut journal = DestructionJournal::new();

        // Drone impulse below threshold bounces off.
        let drone_events = rt.try_smash(
            &mut graph,
            "barricade_01",
            3.0,
            CausalSource::MonsterSmash,
            &mut journal,
        );
        assert!(drone_events.is_empty());
        assert!(!graph.is_broken("barricade_01"));
        assert!(rt.debris().is_empty());

        // Stalker impulse meeting/exceeding threshold smashes barricade and emits debris.
        let stalker_events = rt.try_smash(
            &mut graph,
            "barricade_01",
            12.0,
            CausalSource::MonsterSmash,
            &mut journal,
        );
        assert_eq!(stalker_events.len(), 1);
        assert!(graph.is_broken("barricade_01"));
        assert!(!rt.debris().is_empty());
    }

    #[test]
    fn fire_ignites_oil_barrel_and_spreads_to_adjacent_wood() {
        let mut graph = SupportGraph::new();
        graph.insert_node(spec("oil_01", MaterialClass::OilBarrel, 8.0, 4.0, 1.0));
        graph.insert_node(spec("wood_near", MaterialClass::Wood, 15.0, 8.0, 0.85));
        graph.insert_node(spec("wood_far", MaterialClass::Wood, 15.0, 8.0, 0.85));
        graph.insert_node(spec("stone_near", MaterialClass::BrittleStone, 20.0, 10.0, 0.0));

        let mut rt = DestructionRuntime::default();
        rt.register_spatial("oil_01", Vec3::new(0.0, 0.6, 0.0), Vec3::splat(0.4), 2.0);
        rt.register_spatial("wood_near", Vec3::new(2.0, 0.6, 0.0), Vec3::splat(0.5), 0.0);
        rt.register_spatial("wood_far", Vec3::new(6.0, 0.6, 0.0), Vec3::splat(0.5), 0.0);
        rt.register_spatial("stone_near", Vec3::new(1.0, 0.6, 0.0), Vec3::splat(0.5), 0.0);
        let mut journal = DestructionJournal::new();

        rt.ignite_near(&graph, Vec3::ZERO, 1.0);
        assert!(rt.is_burning("oil_01"));
        assert!(!rt.is_burning("wood_near"));
        assert!(!rt.is_burning("stone_near"));

        let mut collapsed = Vec::new();
        for _ in 0..180 {
            collapsed.extend(rt.step_fire(&mut graph, 1.0 / 60.0, &mut journal));
            if graph.is_broken("wood_near") {
                break;
            }
        }

        assert!(graph.is_broken("oil_01"));
        assert!(graph.is_broken("wood_near"));
        assert!(!graph.is_broken("wood_far"));
        assert!(!graph.is_broken("stone_near"));
        assert!(!rt.is_burning("oil_01"));
        assert!(!rt.is_burning("wood_near"));
        assert!(collapsed.iter().all(|e| e.cause == CausalSource::Fire));
    }

    #[test]
    fn debris_pool_caps_active_chunks_and_puts_them_to_sleep() {
        let mut graph = SupportGraph::new();
        let mut rt = DestructionRuntime::new(4, 1.0);
        let mut journal = DestructionJournal::new();

        for i in 0..3 {
            let id = format!("crate_{i}");
            graph.insert_node(spec(&id, MaterialClass::Wood, 10.0, 5.0, 0.8));
            rt.register_spatial(
                &id,
                Vec3::new(i as f32 * 2.0, 1.0, 0.0),
                Vec3::splat(0.5),
                0.0,
            );
            rt.try_smash(&mut graph, &id, 10.0, CausalSource::MonsterSmash, &mut journal);
        }

        assert_eq!(rt.debris().len(), 3 * DEBRIS_CHUNKS_PER_COLLAPSE);
        let active_initial = rt.debris().iter().filter(|d| !d.sleeping).count();
        assert_eq!(active_initial, 4);

        for _ in 0..70 {
            rt.step_debris(1.0 / 60.0);
        }

        let active_after_sleep = rt.debris().iter().filter(|d| !d.sleeping).count();
        assert_eq!(active_after_sleep, 0);
        assert!(rt
            .debris()
            .iter()
            .all(|d| d.position.y >= d.half_extents.y - 1e-5 && d.velocity == Vec3::ZERO));
    }

    #[test]
    fn severing_rope_anchor_emits_pending_crush_for_hanging_log() {
        let mut graph = SupportGraph::new();
        graph.insert_node(spec("rope_anchor_01", MaterialClass::RopeAnchor, 5.0, 2.0, 0.9));
        graph.insert_node(spec("hanging_log_01", MaterialClass::Wood, 40.0, 18.0, 0.7));
        assert!(graph.add_support_edge("rope_anchor_01", "hanging_log_01"));

        let mut rt = DestructionRuntime::default();
        rt.register_spatial(
            "rope_anchor_01",
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::splat(0.1),
            0.0,
        );
        rt.register_spatial(
            "hanging_log_01",
            Vec3::new(0.0, 2.8, 0.0),
            Vec3::new(1.5, 0.3, 0.3),
            2.2,
        );
        let mut journal = DestructionJournal::new();

        let events = rt.sever_and_record(
            &mut graph,
            "rope_anchor_01",
            CausalSource::PlayerTrap,
            &mut journal,
        );
        assert_eq!(events.len(), 2);

        let crushes = rt.drain_pending_crushes();
        assert_eq!(crushes.len(), 1);
        assert_eq!(crushes[0].node_id, "hanging_log_01");
        assert_eq!(crushes[0].cause, CausalSource::Gravity);
        assert!((crushes[0].radius - 2.2).abs() < 1e-5);
        assert!(rt.drain_pending_crushes().is_empty());
    }
}
