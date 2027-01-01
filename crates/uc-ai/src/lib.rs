//! Honest monster senses (sight, hearing, scent), Notebook observation, and AI.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use serde::{Deserialize, Serialize};
use uc_core::{AlertState, AudioCue, EntityId, MonsterKind, Quat, Vec3};
use uc_ecs::{
    DRONE_ATTACK_WINDUP_S, MonsterBrain, MonsterState, PlayerState, STALKER_ATTACK_WINDUP_S, World,
};
use uc_nav::{NavAgentProfile, NavGrid};
use uc_physics::PhysicsBackend;

const LOS_EPSILON_M: f32 = 0.35;
const OBSERVE_RANGE_M: f32 = 18.0;
const OBSERVE_HALF_FOV_DEG: f32 = 40.0;
/// About three seconds of watching from cover fills the page, one line at a time.
const OBSERVE_RATE_NORMAL: f32 = 0.18;
const OBSERVE_RATE_STEALTH: f32 = 0.32;

const DRONE_EYE_Y: f32 = 0.75;
const STALKER_EYE_Y: f32 = 2.2;
const DRONE_HEAR_THRESHOLD: f32 = 0.16;
const STALKER_HEAR_THRESHOLD: f32 = 0.22;
const STALKER_SCENT_RANGE_M: f32 = 5.5;
const STALKER_HIDE_SEARCH_RADIUS_M: f32 = 9.0;
/// Scent only leads to where the player was at least this long ago, never to where they are now.
const SCENT_MIN_AGE_S: f32 = 1.5;
/// After a failed search the trail is cold for this long.
const SCENT_LOST_S: f32 = 10.0;

/// Notice meter (`MonsterState::suspicion`) level at which a monster stops and stares.
pub const NOTICE_SUSPICIOUS: f32 = 0.4;
/// Notice meter level at which it is sure. A short reaction follows, then the chase.
pub const NOTICE_SPOTTED: f32 = 1.0;
const NOTICE_RATE_FAR: f32 = 0.7;
const NOTICE_RATE_NEAR: f32 = 3.5;
const NOTICE_DECAY_PER_SEC: f32 = 0.25;
/// Multiplier for a player who crouches in cover, lantern off, without moving.
const NOTICE_HOLD_STILL_MULT: f32 = 0.12;
/// Sounds at least this loud (as heard) are investigated at once; softer ones add up.
const LOUD_SOUND: f32 = 0.5;
/// Sounds this loud pull a Drone off anything except a player right next to it.
const DRONE_FIXATE_SOUND: f32 = 0.8;
const DRONE_FIXATE_S: f32 = 4.0;
/// Nothing farther than this reaches a monster, so noise in one room does not empty the next.
const HEARING_LIMIT_M: f32 = 13.0;
/// A Stalker leans into its swing: walking back early gets clear, hesitating needs a sprint.
const STALKER_LUNGE_SPEED: f32 = 1.2;
/// How much of a chaser's extra speed goes into the swing.
const LUNGE_CARRY: f32 = 9.0;
const HEAD_SNAP_S: f32 = 0.2;
const SNIFF_REACTION_S: f32 = 0.6;

/// `MonsterBrain::attack_recovery` is set to this on the very tick a swing lands or misses.
pub const ATTACK_RECOVERY_S: f32 = 0.4;
const ATTACK_HALF_ARC_DEG: f32 = 60.0;
/// Monsters farther from the player than this do not think or move.
pub const SLEEP_DISTANCE_M: f32 = 80.0;
/// Search limit for one path query, enough to cross two city blocks.
const PATH_VISITS: usize = 24_000;
/// How long a body stays where it fell before it is hidden.
pub const CORPSE_LINGER_S: f32 = 2.5;

const OIL_FIRE_DPS: f32 = 18.0;
const OIL_FIRE_STAGGER_S: f32 = 0.25;
pub const SEARCH_DURATION_S: f32 = 5.0;
const CHASE_LOST_LOS_GRACE_S: f32 = 1.5;
const SNIFF_INTERVAL_S: f32 = 1.6;

const SCENT_DEFAULT_MAX_NODES: usize = 32;
const SCENT_SPAWN_INTERVAL_S: f32 = 0.45;
const SCENT_MIN_SPACING_M: f32 = 0.75;
const SCENT_DECAY_PER_SEC: f32 = 0.04;

const MELEE_DRONE_DAMAGE: f32 = 20.0;
const MELEE_DRONE_BACKSTAB: f32 = 100.0;
const MELEE_DRONE_STAGGER_S: f32 = 0.55;
const MELEE_STALKER_DAMAGE: f32 = 10.0;
const MELEE_STALKER_BACKSTAB: f32 = 70.0;
const MELEE_STALKER_STAGGER_S: f32 = 0.9;
const MELEE_STALKER_BACKSTAB_STAGGER_S: f32 = 1.8;
/// Time after a stagger during which another strike hurts but does not stop the monster.
const DRONE_POISE_S: f32 = 0.4;
const STALKER_POISE_S: f32 = 2.5;
/// Strike damage multiplier once the notebook holds the monster's weakness.
pub const KNOWN_WEAKNESS_DAMAGE_MULT: f32 = 1.5;
const KNOCKBACK_DECAY_PER_SEC: f32 = 9.0;
/// No more Drones than this attack at the same time.
pub const MAX_ATTACKERS: usize = 2;
/// The others wait their turn this far from the player.
const RING_M: f32 = 3.6;
/// Drones closer to each other than this move apart.
const ELBOW_ROOM_M: f32 = 1.1;
const ELBOW_SPEED: f32 = 1.2;
/// Smaller Drones than this do no damage.
const HARMLESS_SIZE: f32 = 0.5;
const SMASH_CHARGE_RANGE_M: f32 = 5.0;
const SMASH_REACH_M: f32 = 1.7;

pub const STALKER_SMASH_IMPULSE: f32 = 22.0;
const DRONE_SMASH_IMPULSE: f32 = 5.0;
const DEAD_CORE_Y: f32 = -20.0;

/// Per-archetype vision cone parameters for honest sight checks.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct VisionConfig {
    pub range: f32,
    pub half_fov_deg: f32,
}

impl VisionConfig {
    pub fn for_kind(kind: MonsterKind) -> Self {
        match kind {
            MonsterKind::Drone => Self {
                range: 7.0,
                half_fov_deg: 35.0,
            },
            MonsterKind::Stalker => Self {
                range: 15.0,
                half_fov_deg: 58.0,
            },
        }
    }
}

/// How far away this player can be seen right now, given lantern, crouch and cover.
pub fn effective_vision_range(player: &PlayerState, cfg: VisionConfig) -> f32 {
    let lantern_mult = if player.lantern_lit { 1.25 } else { 0.75 };
    let crouch_mult = if player.crouching { 0.72 } else { 1.0 };
    let hidden_mult = 1.0 - 0.65 * player.hidden_factor.clamp(0.0, 1.0);
    cfg.range * lantern_mult * crouch_mult * hidden_mult
}

/// True when the player crouches in cover with the lantern off and does not move.
/// A monster can then sniff around a step away without being sure.
pub fn is_holding_still(player: &PlayerState, player_speed: f32) -> bool {
    player.crouching && !player.lantern_lit && player.hidden_factor >= 0.5 && player_speed < 0.2
}

/// How fast the notice meter fills (per second) for a player who is in view at `dist` meters.
/// `lit` is the light on the player from world lights, `0..1`. `alerted` monsters notice faster.
pub fn notice_rate(
    player: &PlayerState,
    player_speed: f32,
    dist: f32,
    lit: f32,
    alerted: bool,
    cfg: VisionConfig,
) -> f32 {
    let range = effective_vision_range(player, cfg).max(0.1);
    let closeness = 1.0 - (dist / range).clamp(0.0, 1.0);
    let mut rate = NOTICE_RATE_FAR + (NOTICE_RATE_NEAR - NOTICE_RATE_FAR) * closeness;
    if player.sprinting {
        rate *= 1.5;
    }
    if player.crouching {
        rate *= 0.6;
    }
    rate *= 1.0 - 0.5 * player.hidden_factor.clamp(0.0, 1.0);
    let glow = if player.lantern_lit {
        lit.max(0.6)
    } else {
        lit
    };
    rate *= 0.7 + 0.6 * glow.clamp(0.0, 1.0);
    if alerted {
        rate *= 1.4;
    }
    if is_holding_still(player, player_speed) {
        rate *= NOTICE_HOLD_STILL_MULT;
    }
    rate
}

/// Light reaching `pos` from world point lights, `0..1`.
fn light_exposure(world: &World, pos: Vec3) -> f32 {
    let mut lit = 0.0;
    for (id, light) in &world.lights {
        let Some(tf) = world.transforms.get(id) else {
            continue;
        };
        let falloff = 1.0 - (tf.position.distance(pos) / light.radius.max(0.1)).clamp(0.0, 1.0);
        lit += light.intensity.max(0.0) * falloff * falloff;
    }
    lit.clamp(0.0, 1.0)
}

/// Checks whether a monster has unobstructed line of sight to the player within its cone
/// and effective range scaled by lantern state, crouch posture, and shadow hiding factor.
pub fn can_see_player(
    monster_pos: Vec3,
    monster_yaw: f32,
    player_pos: Vec3,
    player: &PlayerState,
    physics: &impl PhysicsBackend,
    cfg: VisionConfig,
) -> bool {
    let eye_y = if cfg.range > 10.0 {
        STALKER_EYE_Y
    } else {
        DRONE_EYE_Y
    };
    let target_y = if player.crouching { 0.65 } else { 1.1 };
    let effective_range = effective_vision_range(player, cfg);

    let eye = monster_pos + Vec3::new(0.0, eye_y, 0.0);
    let target = player_pos + Vec3::new(0.0, target_y, 0.0);
    let to_target = target - eye;
    let dist = to_target.length();
    if dist > effective_range {
        return false;
    }
    if dist <= 1e-4 {
        return true;
    }

    let forward = forward_from_yaw(monster_yaw);
    let flat_to_target = Vec3::new(to_target.x, 0.0, to_target.z);
    if flat_to_target.length_squared() > 1e-6 {
        let flat_dir = flat_to_target.normalize();
        let cos_angle = forward.dot(flat_dir).clamp(-1.0, 1.0);
        if cos_angle < cfg.half_fov_deg.to_radians().cos() {
            return false;
        }
    }

    !is_ray_blocked(physics, eye, target, dist, LOS_EPSILON_M)
}

/// Acoustic event emitted by footsteps, bells, traps, or destruction.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SoundEvent {
    pub origin: Vec3,
    pub loudness: f32,
}

/// Computes perceived loudness at `monster_pos`, attenuated by distance and wall occlusion.
pub fn heard_loudness(monster_pos: Vec3, sound: &SoundEvent, physics: &impl PhysicsBackend) -> f32 {
    let base_loudness = sound.loudness.max(0.0);
    let dist = (sound.origin - monster_pos).length();
    if dist <= 1e-4 {
        return base_loudness;
    }
    let attenuated = base_loudness / (1.0 + dist * 0.14);

    // Lift ground-level sound origins slightly above y=0 so rays don't graze floor colliders.
    let start = Vec3::new(sound.origin.x, sound.origin.y.max(0.6), sound.origin.z);
    let end = Vec3::new(monster_pos.x, monster_pos.y.max(0.6), monster_pos.z);
    let ray_dist = (end - start).length();
    if ray_dist > 0.4 && is_ray_blocked(physics, start, end, ray_dist, LOS_EPSILON_M) {
        attenuated * 0.45
    } else {
        attenuated
    }
}

/// Single decaying breadcrumb along the player's recent scent trail.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ScentNode {
    pub position: Vec3,
    pub strength: f32,
    pub age_s: f32,
}

/// Bounded ring-like history of player scent breadcrumbs used by Stalkers.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ScentTrail {
    nodes: Vec<ScentNode>,
    max_nodes: usize,
    spawn_timer: f32,
}

impl Default for ScentTrail {
    fn default() -> Self {
        Self::new(SCENT_DEFAULT_MAX_NODES)
    }
}

impl ScentTrail {
    pub fn new(max_nodes: usize) -> Self {
        Self {
            nodes: Vec::new(),
            max_nodes,
            spawn_timer: 0.0,
        }
    }

    pub fn record_player_pos(&mut self, pos: Vec3, dt: f32) {
        let dt = dt.max(0.0);
        for node in &mut self.nodes {
            node.age_s += dt;
            node.strength = (node.strength - SCENT_DECAY_PER_SEC * dt).max(0.0);
        }
        self.nodes.retain(|node| node.strength > 0.01);

        if self.max_nodes == 0 {
            return;
        }

        self.spawn_timer += dt;
        if let Some(last) = self.nodes.last_mut()
            && last.position.distance(pos) < SCENT_MIN_SPACING_M
        {
            last.position = pos;
            last.strength = 1.0;
            last.age_s = 0.0;
            if self.spawn_timer >= SCENT_SPAWN_INTERVAL_S {
                self.spawn_timer = 0.0;
            }
            return;
        }

        if self.nodes.is_empty() || self.spawn_timer >= SCENT_SPAWN_INTERVAL_S {
            self.spawn_timer = 0.0;
            if self.nodes.len() >= self.max_nodes {
                let overflow = self.nodes.len() - self.max_nodes + 1;
                self.nodes.drain(0..overflow);
            }
            self.nodes.push(ScentNode {
                position: pos,
                strength: 1.0,
                age_s: 0.0,
            });
        }
    }

    pub fn strongest_near(&self, pos: Vec3, max_dist: f32) -> Option<Vec3> {
        self.trail_near(pos, max_dist, 0.0)
    }

    /// Like [`Self::strongest_near`], but ignores scent fresher than `min_age_s`.
    pub fn trail_near(&self, pos: Vec3, max_dist: f32, min_age_s: f32) -> Option<Vec3> {
        let mut best: Option<(f32, f32, Vec3)> = None;
        for node in &self.nodes {
            if node.strength <= 0.05 || node.age_s < min_age_s {
                continue;
            }
            let dist = node.position.distance(pos);
            if dist > max_dist {
                continue;
            }
            let better = match best {
                None => true,
                Some((best_strength, best_dist, _)) => {
                    node.strength > best_strength + 1e-5
                        || ((node.strength - best_strength).abs() <= 1e-5 && dist < best_dist)
                }
            };
            if better {
                best = Some((node.strength, dist, node.position));
            }
        }
        best.map(|(_, _, pos)| pos)
    }

    /// Stable digest of the whole trail for replay hashes.
    pub fn state_hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: f32| {
            h = (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3);
        };
        mix(self.spawn_timer);
        for n in &self.nodes {
            for v in [
                n.position.x,
                n.position.y,
                n.position.z,
                n.strength,
                n.age_s,
            ] {
                mix(v);
            }
        }
        h
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.spawn_timer = 0.0;
    }
}

/// Progressive field-journal knowledge unlocked by observing a monster archetype.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MonsterKnowledge {
    pub observed_progress: f32,
    pub senses_unlocked: bool,
    pub habits_unlocked: bool,
    pub weakness_unlocked: bool,
}

/// Player's persistent notebook of observed monster traits.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MonsterNotebook {
    pub entries: BTreeMap<MonsterKind, MonsterKnowledge>,
}

impl MonsterNotebook {
    pub fn step_observation(
        &mut self,
        world: &World,
        physics: &impl PhysicsBackend,
        player_id: EntityId,
        observe_held: bool,
        dt: f32,
    ) -> Option<MonsterKind> {
        if !observe_held {
            return None;
        }
        let dt = dt.max(0.0);
        let (player_tf, player_state) = (
            world.transforms.get(&player_id).copied()?,
            world.players.get(&player_id)?,
        );
        let eye_y = if player_state.crouching { 1.0 } else { 1.5 };
        let player_eye = player_tf.position + Vec3::new(0.0, eye_y, 0.0);
        let look = forward_from_yaw(player_state.yaw);

        let mut closest: Option<(f32, MonsterKind)> = None;
        for (mid, monster) in &world.monsters {
            if !monster.alive || monster.brain.dormant {
                continue;
            }
            let Some(m_tf) = world.transforms.get(mid) else {
                continue;
            };
            let center_y = match monster.kind {
                MonsterKind::Drone => 0.45,
                MonsterKind::Stalker => 1.5,
            };
            let target = m_tf.position + Vec3::new(0.0, center_y, 0.0);
            let dist = (target - player_eye).length();
            if dist > OBSERVE_RANGE_M {
                continue;
            }
            // The player has to actually look at it.
            let flat = Vec3::new(target.x - player_eye.x, 0.0, target.z - player_eye.z);
            if look.dot(flat.normalize_or_zero()) < OBSERVE_HALF_FOV_DEG.to_radians().cos() {
                continue;
            }
            if dist > 0.4 && is_ray_blocked(physics, player_eye, target, dist, 0.4) {
                continue;
            }
            if closest.is_none_or(|(best_dist, _)| dist < best_dist) {
                closest = Some((dist, monster.kind));
            }
        }

        let (_, kind) = closest?;
        let rate = if player_state.crouching || player_state.hidden_factor > 0.3 {
            OBSERVE_RATE_STEALTH
        } else {
            OBSERVE_RATE_NORMAL
        };
        let entry = self.entries.entry(kind).or_default();
        entry.observed_progress = (entry.observed_progress + rate * dt).clamp(0.0, 1.0);
        if entry.observed_progress >= 0.33 {
            entry.senses_unlocked = true;
        }
        if entry.observed_progress >= 0.66 {
            entry.habits_unlocked = true;
        }
        if entry.observed_progress >= 1.0 {
            entry.weakness_unlocked = true;
        }
        Some(kind)
    }

    /// True once the weakness of `kind` is written down: strikes and traps then hit harder.
    pub fn knows_weakness(&self, kind: MonsterKind) -> bool {
        self.entries.get(&kind).is_some_and(|e| e.weakness_unlocked)
    }

    /// Stable digest for replay hashes.
    pub fn state_hash(&self) -> u64 {
        let mut h = 0u64;
        for (kind, e) in &self.entries {
            h = h
                .rotate_left(17)
                .wrapping_add(u64::from(e.observed_progress.to_bits()))
                .wrapping_mul(0x0100_0000_01b3)
                ^ (*kind as u64 + 1);
        }
        h
    }

    pub fn unlocked_count(&self) -> u32 {
        self.entries
            .values()
            .filter(|entry| entry.senses_unlocked)
            .count() as u32
    }

    pub fn max_progress(&self) -> f32 {
        self.entries
            .values()
            .map(|entry| entry.observed_progress)
            .fold(0.0f32, f32::max)
    }
}

/// Summary of events and telemetry emitted during a single AI simulation tick.
#[derive(Clone, Debug, PartialEq)]
pub struct AiStepOutput {
    pub sound_cues: Vec<(AudioCue, Vec3)>,
    pub smash_requests: Vec<(String, f32)>,
    pub player_damage: f32,
    /// Finished swings that the player got away from.
    pub attacks_dodged: u32,
    pub highest_alert: AlertState,
    pub nearest_monster_dist: f32,
}

impl Default for AiStepOutput {
    fn default() -> Self {
        Self {
            sound_cues: Vec::new(),
            smash_requests: Vec::new(),
            player_damage: 0.0,
            attacks_dodged: 0,
            highest_alert: AlertState::Calm,
            nearest_monster_dist: f32::INFINITY,
        }
    }
}

/// Fixed per-archetype behavior numbers.
struct Temper {
    patrol_speed: f32,
    investigate_speed: f32,
    search_speed: f32,
    chase_speed: f32,
    turn_rate: f32,
    hear_threshold: f32,
    /// Distance at which it starts a swing, and distance the swing actually covers.
    attack_start: f32,
    attack_reach: f32,
    windup: f32,
    attack_cooldown: f32,
    damage: f32,
    /// Standing stare between "sure" and the chase.
    spotted_reaction: f32,
    search_time: f32,
    patrol_pause: f32,
}

impl Temper {
    fn of(kind: MonsterKind) -> Self {
        match kind {
            MonsterKind::Drone => Self {
                patrol_speed: 1.7,
                investigate_speed: 3.4,
                search_speed: 2.2,
                chase_speed: 4.0,
                turn_rate: 8.0,
                hear_threshold: DRONE_HEAR_THRESHOLD,
                attack_start: 1.3,
                attack_reach: 1.6,
                windup: DRONE_ATTACK_WINDUP_S,
                attack_cooldown: 1.1,
                damage: 16.0,
                spotted_reaction: 0.4,
                search_time: 3.5,
                patrol_pause: 1.6,
            },
            MonsterKind::Stalker => Self {
                patrol_speed: 1.5,
                investigate_speed: 2.4,
                search_speed: 2.1,
                chase_speed: 4.6,
                turn_rate: 6.0,
                hear_threshold: STALKER_HEAR_THRESHOLD,
                attack_start: 1.7,
                attack_reach: 2.1,
                windup: STALKER_ATTACK_WINDUP_S,
                attack_cooldown: 1.3,
                damage: 35.0,
                spotted_reaction: 0.55,
                search_time: SEARCH_DURATION_S,
                patrol_pause: 1.2,
            },
        }
    }

    /// Small ones are slower, weaker, half deaf and have shorter arms. The tiniest cannot hurt.
    fn scaled(mut self, size: f32) -> Self {
        let pace = 0.75 + 0.25 * size;
        self.patrol_speed *= pace;
        self.investigate_speed *= pace;
        self.search_speed *= pace;
        self.chase_speed *= pace;
        self.hear_threshold /= size.clamp(0.4, 1.0);
        let reach = 0.6 + 0.4 * size;
        self.attack_start *= reach;
        self.attack_reach *= reach;
        self.damage *= if size < HARMLESS_SIZE { 0.0 } else { size };
        self
    }
}

/// Which Drones may close in this tick. The others keep a ring around the player.
fn drones_in_front(world: &World) -> Vec<EntityId> {
    let Some(player) = world.primary_player() else {
        return Vec::new();
    };
    let at = world.transforms[&player].position;
    let mut near: Vec<(bool, f32, EntityId)> = (world.monsters.iter())
        .filter(|(_, m)| m.kind == MonsterKind::Drone && m.alive && !m.brain.dormant)
        .filter(|(_, m)| m.alert == AlertState::Chasing)
        .map(|(&id, m)| {
            let swinging = m.brain.attack_windup > 0.0 || m.brain.attack_recovery > 0.0;
            (!swinging, world.transforms[&id].position.distance(at), id)
        })
        .collect();
    near.sort_by(|a, b| (a.0.cmp(&b.0)).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    (near.into_iter().take(MAX_ATTACKERS).map(|n| n.2)).collect()
}

/// Advances all live monsters deterministically using honest senses, fire hazards,
/// tiled `NavGrid` pathfinding, and hiding-spot searches without wallhack knowledge.
///
/// Seeing the player fills a notice meter (`suspicion`). A full meter leads to a short
/// standing reaction and only then to a chase, so breaking line of sight in time works.
pub fn step_monsters(
    world: &mut World,
    physics: &impl PhysicsBackend,
    nav: &NavGrid,
    sounds: &[SoundEvent],
    scent: &ScentTrail,
    dt: f32,
) -> AiStepOutput {
    let dt = dt.max(0.0);
    let mut output = AiStepOutput::default();

    let player_info = world.primary_player().and_then(|pid| {
        let tf = world.transforms.get(&pid).copied()?;
        let state = world.players.get(&pid)?.clone();
        let vel = world.velocities.get(&pid).copied().unwrap_or_default().0;
        Some((tf.position, state, Vec3::new(vel.x, 0.0, vel.z).length()))
    });
    let player_lit = player_info
        .as_ref()
        .map_or(0.0, |(pos, _, _)| light_exposure(world, *pos));

    let ignited_pools: Vec<(Vec3, f32)> = world
        .oil_pools
        .iter()
        .filter(|(_, pool)| pool.ignited)
        .filter_map(|(eid, pool)| {
            world
                .transforms
                .get(eid)
                .map(|tf| (tf.position, pool.radius))
        })
        .collect();

    let hiding_spots: Vec<Vec3> = world
        .hiding_spots
        .keys()
        .filter_map(|eid| world.transforms.get(eid).map(|tf| tf.position))
        .collect();

    let name_to_id: BTreeMap<String, EntityId> = world
        .names
        .iter()
        .filter(|(_, name)| name.0.ends_with("_core"))
        .map(|(eid, name)| (name.0.clone(), *eid))
        .collect();

    let monster_ids: Vec<EntityId> = world.monsters.keys().copied().collect();
    let in_front = drones_in_front(world);

    for mid in monster_ids {
        let (mut monster, mut tf) = match (
            world.monsters.get(&mid).cloned(),
            world.transforms.get(&mid).copied(),
        ) {
            (Some(m), Some(t)) => (m, t),
            _ => continue,
        };
        let mut vel = uc_ecs::Velocity::default();

        if monster.brain.dormant {
            world.velocities.insert(mid, vel);
            continue;
        }

        if !monster.alive {
            // The body stays where it fell long enough for a death animation, then goes away.
            monster.brain.dead_for += dt;
            if monster.brain.dead_for >= CORPSE_LINGER_S {
                tf.position.y = DEAD_CORE_Y;
            }
            world.velocities.insert(mid, vel);
            world.transforms.insert(mid, tf);
            sync_core_transform(
                world,
                mid,
                tf.position,
                monster.facing_yaw,
                monster.kind,
                false,
                &name_to_id,
            );
            world.monsters.insert(mid, monster);
            continue;
        }

        if let Some((player_pos, _, _)) = &player_info {
            let pdist = player_pos.distance(tf.position);
            if pdist > SLEEP_DISTANCE_M && !monster.brain.pinned {
                // Too far to see, hear or matter: frozen until the player comes back.
                world.velocities.insert(mid, vel);
                continue;
            }
            output.nearest_monster_dist = output.nearest_monster_dist.min(pdist);
        }

        let size = tf.scale.x;
        let temper = Temper::of(monster.kind).scaled(size);
        let profile = nav_profile_for_kind(monster.kind);
        let vis_cfg = VisionConfig::for_kind(monster.kind);

        monster.stagger_timer = (monster.stagger_timer - dt).max(0.0);
        monster.attack_cooldown = (monster.attack_cooldown - dt).max(0.0);
        let was_burning = monster.burn_timer > 0.0;
        monster.burn_timer = (monster.burn_timer - dt).max(0.0);
        monster.brain.poise = (monster.brain.poise - dt).max(0.0);
        monster.brain.fixation = (monster.brain.fixation - dt).max(0.0);
        monster.brain.scent_lost = (monster.brain.scent_lost - dt).max(0.0);
        monster.brain.attack_recovery = (monster.brain.attack_recovery - dt).max(0.0);
        if monster.brain.pinned {
            monster.stagger_timer = monster.stagger_timer.max(0.1);
        }

        let in_fire = ignited_pools.iter().any(|(pool_pos, radius)| {
            let dx = tf.position.x - pool_pos.x;
            let dz = tf.position.z - pool_pos.z;
            let dy = (tf.position.y - pool_pos.y).abs();
            dx * dx + dz * dz <= radius * radius && dy <= 2.5
        });

        if in_fire {
            monster.hp = (monster.hp - OIL_FIRE_DPS * dt).max(0.0);
            monster.burn_timer = 1.0;
            // A Drone flails helplessly in fire. A Stalker only flinches when it catches fire,
            // then keeps coming while it burns.
            if monster.stagger_timer <= 0.0 && (monster.kind == MonsterKind::Drone || !was_burning)
            {
                monster.stagger_timer = OIL_FIRE_STAGGER_S;
            }
            if monster.hp <= 0.0 {
                kill_monster(&mut monster);
                let yaw = monster.facing_yaw;
                let kind = monster.kind;
                world.monsters.insert(mid, monster);
                world.velocities.insert(mid, vel);
                sync_core_transform(world, mid, tf.position, yaw, kind, false, &name_to_id);
                continue;
            }
        }

        let sees_player = monster.brain.fixation <= 0.0
            && player_info.as_ref().is_some_and(|(p_pos, p_state, _)| {
                can_see_player(
                    tf.position,
                    monster.facing_yaw,
                    *p_pos,
                    p_state,
                    physics,
                    vis_cfg,
                )
            });

        let mut loudest_sound: Option<(f32, Vec3)> = None;
        for sound in sounds {
            if sound.origin.distance(tf.position) > HEARING_LIMIT_M {
                continue;
            }
            let eff = heard_loudness(tf.position, sound, physics);
            if eff >= temper.hear_threshold && loudest_sound.is_none_or(|(best, _)| eff > best) {
                loudest_sound = Some((eff, sound.origin));
            }
        }

        let mut move_target: Option<(Vec3, f32)> = None;
        let mut can_smash = false;

        if monster.stagger_timer > 0.0 {
            monster.alert = AlertState::Staggered;
            monster.brain.attack_windup = 0.0;
            monster.brain.attack_recovery = 0.0;
            monster.brain.reaction = 0.0;
            if monster.brain.knockback.length_squared() > 1e-4 {
                let push = monster.brain.knockback;
                let next = advance_with_nav_slide(tf.position, push * dt, nav, profile);
                if dt > 1e-6 {
                    vel.0 = (next - tf.position) / dt;
                }
                tf.position = next;
                monster.brain.knockback =
                    push * (1.0 - KNOCKBACK_DECAY_PER_SEC * dt).clamp(0.0, 1.0);
            }
        } else {
            monster.brain.knockback = Vec3::ZERO;
            if monster.alert == AlertState::Staggered {
                if sees_player {
                    monster.alert = AlertState::Chasing;
                } else if monster.last_known_pos.is_some() {
                    monster.alert = AlertState::Searching;
                    monster.search_timer = temper.search_time;
                } else {
                    monster.alert = AlertState::Calm;
                }
            }

            sense(
                &mut monster,
                &tf.position,
                player_info.as_ref(),
                player_lit,
                sees_player,
                loudest_sound,
                scent,
                vis_cfg,
                &temper,
                dt,
                &mut output,
            );

            if monster.brain.attack_windup > 0.0 {
                // Committed to a swing: it barely turns, so stepping aside or back works.
                monster.brain.attack_windup = (monster.brain.attack_windup - dt).max(0.0);
                if let Some((player_pos, p_state, _)) = &player_info {
                    turn_toward(
                        &mut monster.facing_yaw,
                        tf.position,
                        *player_pos,
                        temper.turn_rate * 0.15,
                        dt,
                    );
                    if monster.kind == MonsterKind::Stalker
                        && horizontal_distance(tf.position, *player_pos) > 1.0
                    {
                        // One that came running carries its speed into the swing.
                        let hurry = (monster.brain.chase_speed_mult - 1.0).max(0.0);
                        let lunge = STALKER_LUNGE_SPEED + hurry * LUNGE_CARRY;
                        let step = forward_from_yaw(monster.facing_yaw) * lunge * dt;
                        let next = advance_with_nav_slide(tf.position, step, nav, profile);
                        if dt > 1e-6 {
                            vel.0 = (next - tf.position) / dt;
                        }
                        tf.position = next;
                    }
                    if monster.brain.attack_windup <= 0.0 {
                        monster.attack_cooldown = temper.attack_cooldown;
                        monster.brain.attack_recovery = ATTACK_RECOVERY_S;
                        if swing_connects(
                            tf.position,
                            monster.facing_yaw,
                            *player_pos,
                            temper.attack_reach,
                        ) && sees_player_unobstructed(
                            tf.position,
                            *player_pos,
                            p_state,
                            monster.kind,
                            physics,
                        ) {
                            output.player_damage += temper.damage;
                        } else {
                            output.attacks_dodged += 1;
                            output
                                .sound_cues
                                .push((AudioCue::PlayerStrike, tf.position));
                        }
                    }
                }
            } else if monster.brain.attack_recovery > 0.0 {
                // Overbalanced after the swing.
            } else if monster.brain.reaction > 0.0 {
                monster.brain.reaction = (monster.brain.reaction - dt).max(0.0);
                if let Some(lkp) = monster.last_known_pos {
                    turn_toward(
                        &mut monster.facing_yaw,
                        tf.position,
                        lkp,
                        temper.turn_rate,
                        dt,
                    );
                }
                if monster.brain.reaction <= 0.0 && monster.suspicion >= NOTICE_SPOTTED {
                    monster.alert = if sees_player {
                        AlertState::Chasing
                    } else {
                        // Slipped away in time: it checks the last place it saw them instead.
                        monster.suspicion = 0.6;
                        AlertState::Suspicious
                    };
                    monster.search_timer = temper.search_time;
                }
            } else {
                match monster.alert {
                    AlertState::Staggered | AlertState::Dead => {}
                    AlertState::Chasing => {
                        can_smash = true;
                        let target = monster.last_known_pos.unwrap_or(tf.position);
                        let mult = if monster.brain.chase_speed_mult > 0.0 {
                            monster.brain.chase_speed_mult
                        } else {
                            1.0
                        };

                        let mut in_reach = false;
                        if let Some((player_pos, p_state, _)) = &player_info
                            && tf.position.distance(*player_pos) <= temper.attack_start
                            && sees_player_unobstructed(
                                tf.position,
                                *player_pos,
                                p_state,
                                monster.kind,
                                physics,
                            )
                        {
                            in_reach = true;
                            turn_toward(
                                &mut monster.facing_yaw,
                                tf.position,
                                *player_pos,
                                temper.turn_rate,
                                dt,
                            );
                            if monster.attack_cooldown <= 0.0 {
                                monster.brain.attack_windup = temper.windup;
                                monster.brain.attack_windup_total = temper.windup;
                                output
                                    .sound_cues
                                    .push((AudioCue::MonsterGrowl, tf.position));
                            }
                        }

                        if !sees_player {
                            monster.search_timer = (monster.search_timer - dt).max(0.0);
                            let dist_to_lkp = horizontal_distance(tf.position, target);
                            if dist_to_lkp <= 0.85
                                || monster.search_timer
                                    <= temper.search_time - CHASE_LOST_LOS_GRACE_S
                            {
                                monster.alert = AlertState::Searching;
                                monster.search_timer = temper.search_time;
                                monster.suspicion = 0.6;
                                if monster.kind == MonsterKind::Stalker {
                                    output
                                        .sound_cues
                                        .push((AudioCue::MonsterSniff, tf.position));
                                }
                            }
                        }

                        let waits = monster.kind == MonsterKind::Drone
                            && in_front.len() >= MAX_ATTACKERS
                            && !in_front.contains(&mid);
                        if waits && monster.alert == AlertState::Chasing {
                            // Its turn has not come: it circles instead of piling on.
                            monster.brain.attack_windup = 0.0;
                            let away = Vec3::new(tf.position.x - target.x, 0.0, tf.position.z - target.z);
                            if away.length() > RING_M + 0.6 {
                                move_target = Some((target, temper.chase_speed * mult));
                            } else {
                                let side = if mid.index % 2 == 0 { 0.5 } else { -0.5 };
                                let out = Quat::from_rotation_y(side) * away.normalize_or_zero();
                                let spot = target + out * RING_M;
                                if !nav.is_blocked(spot, profile) {
                                    move_target = Some((spot, temper.patrol_speed));
                                }
                            }
                        } else if !in_reach && monster.alert == AlertState::Chasing {
                            move_target = Some((target, temper.chase_speed * mult));
                        }
                    }
                    AlertState::Searching => {
                        can_smash = true;
                        let prev_search_timer = monster.search_timer;
                        monster.search_timer = (monster.search_timer - dt).max(0.0);

                        if sees_player && monster.suspicion >= NOTICE_SUSPICIOUS {
                            // Something is there: stop and stare until sure, or until it is gone.
                            monster.search_timer = monster.search_timer.max(1.0);
                            if let Some((player_pos, _, _)) = &player_info {
                                turn_toward(
                                    &mut monster.facing_yaw,
                                    tf.position,
                                    *player_pos,
                                    temper.turn_rate * 0.4,
                                    dt,
                                );
                            }
                        } else if let Some(lkp) = monster.last_known_pos {
                            let (search_target, stop_at) = if monster.kind == MonsterKind::Stalker {
                                match nearest_hiding_spot_to(lkp, &hiding_spots) {
                                    Some(spot) => (spot, 1.2),
                                    None => (lkp, 0.75),
                                }
                            } else {
                                (lkp, 0.75)
                            };
                            let dist_to_target = horizontal_distance(tf.position, search_target);
                            if dist_to_target <= 1.8
                                && monster.kind == MonsterKind::Stalker
                                && (prev_search_timer / SNIFF_INTERVAL_S).floor()
                                    != (monster.search_timer / SNIFF_INTERVAL_S).floor()
                            {
                                output
                                    .sound_cues
                                    .push((AudioCue::MonsterSniff, tf.position));
                            }
                            if dist_to_target > stop_at {
                                move_target = Some((search_target, temper.search_speed));
                            } else {
                                // Look left and right.
                                let sweep = (monster.search_timer * 1.8).sin();
                                monster.facing_yaw += sweep * 1.3 * dt;
                            }
                        }

                        if monster.search_timer <= 0.0 {
                            monster.alert = AlertState::Calm;
                            monster.last_known_pos = None;
                            monster.suspicion = 0.0;
                            monster.brain.scent_lost = SCENT_LOST_S;
                        }
                    }
                    AlertState::Suspicious => {
                        if sees_player {
                            if let Some((player_pos, _, _)) = &player_info {
                                turn_toward(
                                    &mut monster.facing_yaw,
                                    tf.position,
                                    *player_pos,
                                    temper.turn_rate * 0.4,
                                    dt,
                                );
                            }
                            monster.search_timer = monster.search_timer.max(2.0);
                        } else {
                            monster.search_timer = (monster.search_timer - dt).max(0.0);
                            match monster.last_known_pos {
                                Some(lkp) if horizontal_distance(tf.position, lkp) <= 0.9 => {
                                    monster.alert = AlertState::Searching;
                                    monster.search_timer = temper.search_time;
                                    if monster.kind == MonsterKind::Stalker {
                                        output
                                            .sound_cues
                                            .push((AudioCue::MonsterSniff, tf.position));
                                    }
                                }
                                Some(lkp) => {
                                    move_target = Some((lkp, temper.investigate_speed));
                                }
                                None => monster.alert = AlertState::Calm,
                            }
                            if monster.alert == AlertState::Suspicious
                                && monster.search_timer <= 0.0
                            {
                                monster.alert = AlertState::Calm;
                                monster.last_known_pos = None;
                                move_target = None;
                            }
                        }
                    }
                    AlertState::Calm => {
                        if monster.brain.patrol_wait > 0.0 {
                            monster.brain.patrol_wait = (monster.brain.patrol_wait - dt).max(0.0);
                        } else if !monster.patrol_points.is_empty() {
                            let count = monster.patrol_points.len();
                            let idx = monster.patrol_index % count;
                            if horizontal_distance(tf.position, monster.patrol_points[idx]) <= 0.6 {
                                monster.patrol_index = (idx + 1) % count;
                                monster.brain.patrol_wait = temper.patrol_pause;
                            } else {
                                move_target =
                                    Some((monster.patrol_points[idx], temper.patrol_speed));
                            }
                        }
                    }
                }
            }

            // Drones do not walk through each other.
            if monster.kind == MonsterKind::Drone
                && let Some(gap) = (world.monsters.iter())
                    .filter(|(id, m)| **id != mid && m.alive && !m.brain.dormant)
                    .map(|(id, _)| tf.position - world.transforms[id].position)
                    .map(|d| Vec3::new(d.x, 0.0, d.z))
                    .filter(|d| d.length() < ELBOW_ROOM_M && d.length() > 1e-3)
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
            {
                let push = gap.normalize() * (ELBOW_SPEED * dt);
                tf.position = advance_with_nav_slide(tf.position, push, nav, profile);
            }

            if let Some((goal, speed)) = move_target {
                let to_goal = Vec3::new(goal.x - tf.position.x, 0.0, goal.z - tf.position.z);
                let goal_dist = to_goal.length();
                let ahead = to_goal.normalize_or_zero();
                let obstacle_within = |reach: f32| {
                    nav.blocking_dynamic_obstacle(
                        tf.position,
                        tf.position + ahead * reach.min(goal_dist),
                        profile,
                    )
                };
                let mut charging = false;
                if can_smash {
                    if let Some(obs_id) = obstacle_within(SMASH_REACH_M) {
                        let impulse = match monster.kind {
                            MonsterKind::Stalker => STALKER_SMASH_IMPULSE,
                            MonsterKind::Drone => DRONE_SMASH_IMPULSE,
                        };
                        output.smash_requests.push((obs_id, impulse));
                    }
                    // A Stalker goes through barricades instead of around them.
                    charging = monster.kind == MonsterKind::Stalker
                        && monster.alert == AlertState::Chasing
                        && obstacle_within(SMASH_CHARGE_RANGE_M).is_some();
                }

                let waypoint = if charging {
                    goal
                } else {
                    next_path_waypoint(tf.position, goal, nav, profile)
                };
                let delta = Vec3::new(waypoint.x - tf.position.x, 0.0, waypoint.z - tf.position.z);
                let flat_len = delta.length();
                if flat_len > 1e-3 {
                    let dir = delta / flat_len;
                    let step_len = (speed * dt).min(flat_len);
                    let next_pos =
                        advance_with_nav_slide(tf.position, dir * step_len, nav, profile);
                    let moved = next_pos - tf.position;
                    vel.0 = if dt > 1e-6 { moved / dt } else { Vec3::ZERO };
                    tf.position = next_pos;
                    turn_toward(
                        &mut monster.facing_yaw,
                        Vec3::ZERO,
                        dir,
                        temper.turn_rate,
                        dt,
                    );
                }
            }
        }

        tf.rotation = Quat::from_rotation_y(monster.facing_yaw);
        if alert_rank(monster.alert) > alert_rank(output.highest_alert) {
            output.highest_alert = monster.alert;
        }

        let pos = tf.position;
        let yaw = monster.facing_yaw;
        let kind = monster.kind;
        let alive = monster.alive;

        world.monsters.insert(mid, monster);
        world.transforms.insert(mid, tf);
        world.velocities.insert(mid, vel);
        sync_core_transform(world, mid, pos, yaw, kind, alive, &name_to_id);
    }

    output
}

/// Updates alertness from sight, sound and scent. Movement is decided afterwards.
#[allow(clippy::too_many_arguments)]
fn sense(
    monster: &mut MonsterState,
    pos: &Vec3,
    player: Option<&(Vec3, PlayerState, f32)>,
    player_lit: f32,
    sees_player: bool,
    loudest_sound: Option<(f32, Vec3)>,
    scent: &ScentTrail,
    vis_cfg: VisionConfig,
    temper: &Temper,
    dt: f32,
    output: &mut AiStepOutput,
) {
    let pos = *pos;
    let chasing = monster.alert == AlertState::Chasing;
    let committed = monster.suspicion >= NOTICE_SPOTTED && monster.brain.reaction > 0.0;
    let player_dist = player.map_or(f32::INFINITY, |(p, _, _)| p.distance(pos));

    if sees_player && let Some((player_pos, p_state, p_speed)) = player {
        if chasing {
            monster.last_known_pos = Some(*player_pos);
            monster.suspicion = NOTICE_SPOTTED;
            monster.search_timer = temper.search_time;
        } else if committed {
            monster.last_known_pos = Some(*player_pos);
        } else {
            let alerted = monster.alert != AlertState::Calm;
            let rate = notice_rate(p_state, *p_speed, player_dist, player_lit, alerted, vis_cfg);
            monster.suspicion += rate * dt;
            if monster.suspicion >= NOTICE_SPOTTED {
                monster.suspicion = NOTICE_SPOTTED;
                monster.last_known_pos = Some(*player_pos);
                monster.brain.reaction = temper.spotted_reaction;
                if monster.alert == AlertState::Calm {
                    monster.alert = AlertState::Suspicious;
                }
                output.sound_cues.push((AudioCue::MonsterGrowl, pos));
            } else if monster.suspicion >= NOTICE_SUSPICIOUS {
                monster.last_known_pos = Some(*player_pos);
                if monster.alert == AlertState::Calm {
                    monster.alert = AlertState::Suspicious;
                    monster.search_timer = 4.0;
                    output.sound_cues.push((AudioCue::MonsterGrowl, pos));
                }
            }
        }
    } else if !chasing && !committed {
        monster.suspicion = (monster.suspicion - NOTICE_DECAY_PER_SEC * dt).max(0.0);
    }
    if committed {
        return;
    }

    if let Some((eff, origin)) = loudest_sound {
        // Drones run to noise. A loud one even breaks a chase, unless the player is in reach.
        let fixates =
            monster.kind == MonsterKind::Drone && eff >= DRONE_FIXATE_SOUND && player_dist > 3.0;
        if fixates {
            monster.brain.fixation = DRONE_FIXATE_S;
        }
        if chasing && !fixates {
            if !sees_player {
                monster.last_known_pos = Some(origin);
            }
        } else if fixates || !sees_player {
            let was_calm = monster.alert == AlertState::Calm;
            if fixates || eff >= LOUD_SOUND {
                monster.suspicion = monster.suspicion.max(0.6);
            } else {
                monster.suspicion += eff * 0.9;
            }
            monster.suspicion = monster.suspicion.min(0.9);
            if monster.suspicion >= NOTICE_SUSPICIOUS {
                monster.alert = AlertState::Suspicious;
                monster.last_known_pos = Some(origin);
                monster.search_timer = temper.search_time.max(4.5);
                if was_calm {
                    monster.brain.reaction = HEAD_SNAP_S;
                    output.sound_cues.push((AudioCue::MonsterGrowl, pos));
                }
            }
        }
    } else if monster.kind == MonsterKind::Stalker
        && monster.alert == AlertState::Calm
        && monster.brain.scent_lost <= 0.0
        && let Some(trail) = scent.trail_near(pos, STALKER_SCENT_RANGE_M, SCENT_MIN_AGE_S)
    {
        monster.alert = AlertState::Suspicious;
        monster.last_known_pos = Some(trail);
        monster.suspicion = monster.suspicion.max(NOTICE_SUSPICIOUS);
        monster.search_timer = 4.0;
        monster.brain.reaction = SNIFF_REACTION_S;
        output.sound_cues.push((AudioCue::MonsterSniff, pos));
    }
}

/// Marks a monster dead where it stands. It is harmless from this moment on.
pub fn kill_monster(monster: &mut MonsterState) {
    monster.hp = 0.0;
    monster.alive = false;
    monster.alert = AlertState::Dead;
    monster.stagger_timer = 0.0;
    monster.brain = MonsterBrain::default();
}

/// Takes a monster out of play until [`wake_monster`]: hidden, silent and untouchable.
pub fn send_dormant(world: &mut World, id: EntityId) {
    if let Some(m) = world.monsters.get_mut(&id) {
        m.brain = MonsterBrain {
            dormant: true,
            ..Default::default()
        };
    }
    place_monster(world, id, None);
}

/// Brings a dormant monster into play at `pos`.
pub fn wake_monster(world: &mut World, id: EntityId, pos: Vec3, facing_yaw: f32) {
    if let Some(m) = world.monsters.get_mut(&id) {
        m.brain.dormant = false;
        m.facing_yaw = facing_yaw;
    }
    place_monster(world, id, Some(pos));
}

fn place_monster(world: &mut World, id: EntityId, pos: Option<Vec3>) {
    let Some((kind, yaw)) = world.monsters.get(&id).map(|m| (m.kind, m.facing_yaw)) else {
        return;
    };
    let Some(tf) = world.transforms.get_mut(&id) else {
        return;
    };
    match pos {
        Some(p) => tf.position = p,
        None => tf.position.y = DEAD_CORE_Y,
    }
    tf.rotation = Quat::from_rotation_y(yaw);
    let at = tf.position;
    let name_to_id: BTreeMap<String, EntityId> = world
        .names
        .iter()
        .map(|(eid, name)| (name.0.clone(), *eid))
        .collect();
    sync_core_transform(world, id, at, yaw, kind, pos.is_some(), &name_to_id);
}

fn swing_connects(monster_pos: Vec3, yaw: f32, player_pos: Vec3, reach: f32) -> bool {
    let to_player = Vec3::new(
        player_pos.x - monster_pos.x,
        0.0,
        player_pos.z - monster_pos.z,
    );
    let dist = to_player.length();
    if dist > reach || (player_pos.y - monster_pos.y).abs() > 2.0 {
        return false;
    }
    dist <= 0.5
        || forward_from_yaw(yaw).dot(to_player / dist) >= ATTACK_HALF_ARC_DEG.to_radians().cos()
}

/// What a player strike did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StrikeOutcome {
    pub target: Option<EntityId>,
    pub killed: bool,
    /// The monster had not found the player and was hit from behind.
    pub from_behind: bool,
    /// The strike interrupted it. `false` on a hit means it shrugged the blow off.
    pub staggered: bool,
}

/// True when a strike on `monster` from `player_pos` would count as an ambush.
pub fn is_unaware_from_behind(monster: &MonsterState, monster_pos: Vec3, player_pos: Vec3) -> bool {
    if !monster.alive
        || monster.brain.dormant
        || monster.suspicion >= NOTICE_SPOTTED
        || !matches!(
            monster.alert,
            AlertState::Calm | AlertState::Suspicious | AlertState::Searching
        )
    {
        return false;
    }
    let to_player = Vec3::new(
        player_pos.x - monster_pos.x,
        0.0,
        player_pos.z - monster_pos.z,
    );
    forward_from_yaw(monster.facing_yaw).dot(to_player.normalize_or_zero()) < -0.3
}

/// Resolves a player melee strike against the closest live monster in front within `max_range`.
/// Returns `(hit_something, target_id, killed)`.
pub fn player_melee_strike(
    world: &mut World,
    player_id: EntityId,
    max_range: f32,
) -> (bool, Option<EntityId>, bool) {
    let out = strike_monster(world, player_id, max_range, &MonsterNotebook::default());
    (out.target.is_some(), out.target, out.killed)
}

/// Resolves a player strike. Knowing a monster's weakness makes it hurt more, and hitting an
/// unaware monster from behind does far more than a blow it can see coming.
pub fn strike_monster(
    world: &mut World,
    player_id: EntityId,
    max_range: f32,
    notebook: &MonsterNotebook,
) -> StrikeOutcome {
    let mut out = StrikeOutcome::default();
    let (player_pos, player_yaw) = match (
        world.transforms.get(&player_id).copied(),
        world.players.get(&player_id),
    ) {
        (Some(tf), Some(p)) => (tf.position, p.yaw),
        _ => return out,
    };
    let forward = forward_from_yaw(player_yaw);

    let mut closest: Option<(f32, EntityId)> = None;
    for (mid, monster) in &world.monsters {
        if !monster.alive || monster.brain.dormant || monster.brain.pinned {
            continue;
        }
        let Some(m_tf) = world.transforms.get(mid) else {
            continue;
        };
        let to_monster = m_tf.position - player_pos;
        let flat = Vec3::new(to_monster.x, 0.0, to_monster.z);
        let dist = flat.length();
        // A small body has to be a little closer to be hit.
        if dist > max_range - 0.35 * (1.0 - m_tf.scale.x).max(0.0) {
            continue;
        }
        let in_arc = if dist <= 0.9 {
            true
        } else {
            forward.dot(flat / dist) >= -0.001
        };
        if in_arc && closest.is_none_or(|(best_dist, _)| dist < best_dist) {
            closest = Some((dist, *mid));
        }
    }

    let Some((_, target_id)) = closest else {
        return out;
    };
    let (Some(mut monster), Some(m_tf)) = (
        world.monsters.get(&target_id).cloned(),
        world.transforms.get(&target_id).copied(),
    ) else {
        return out;
    };
    let m_pos = m_tf.position;
    out.target = Some(target_id);
    out.from_behind = is_unaware_from_behind(&monster, m_pos, player_pos);

    let (damage, stagger, poise, push) = match (monster.kind, out.from_behind) {
        (MonsterKind::Drone, false) => (
            MELEE_DRONE_DAMAGE,
            MELEE_DRONE_STAGGER_S,
            DRONE_POISE_S,
            5.0,
        ),
        (MonsterKind::Drone, true) => (
            MELEE_DRONE_BACKSTAB,
            MELEE_DRONE_STAGGER_S,
            DRONE_POISE_S,
            5.0,
        ),
        (MonsterKind::Stalker, false) => (
            MELEE_STALKER_DAMAGE,
            MELEE_STALKER_STAGGER_S,
            STALKER_POISE_S,
            1.6,
        ),
        (MonsterKind::Stalker, true) => (
            MELEE_STALKER_BACKSTAB,
            MELEE_STALKER_BACKSTAB_STAGGER_S,
            STALKER_POISE_S,
            1.6,
        ),
    };
    let known = notebook.knows_weakness(monster.kind);
    let damage = if known {
        damage * KNOWN_WEAKNESS_DAMAGE_MULT
    } else {
        damage
    };

    monster.hp = (monster.hp - damage).max(0.0);
    monster.last_known_pos = Some(player_pos);
    if monster.hp <= 0.0 {
        kill_monster(&mut monster);
        out.killed = true;
    } else if monster.brain.poise <= 0.0 {
        out.staggered = true;
        monster.alert = AlertState::Staggered;
        monster.stagger_timer = monster.stagger_timer.max(stagger);
        monster.brain.poise = stagger + poise;
        monster.brain.attack_windup = 0.0;
        monster.brain.reaction = 0.0;
        monster.brain.knockback = Vec3::new(m_pos.x - player_pos.x, 0.0, m_pos.z - player_pos.z)
            .normalize_or_zero()
            * push;
    } else if monster.alert != AlertState::Staggered {
        // Shrugged off, and now it knows exactly who did that.
        monster.alert = AlertState::Chasing;
        monster.suspicion = NOTICE_SPOTTED;
        monster.search_timer = SEARCH_DURATION_S;
    }

    let m_yaw = monster.facing_yaw;
    let m_kind = monster.kind;
    world.monsters.insert(target_id, monster);

    if out.killed {
        let name_to_id: BTreeMap<String, EntityId> = world
            .names
            .iter()
            .map(|(eid, name)| (name.0.clone(), *eid))
            .collect();
        sync_core_transform(world, target_id, m_pos, m_yaw, m_kind, false, &name_to_id);
    }
    out
}

fn forward_from_yaw(yaw: f32) -> Vec3 {
    Vec3::new(-yaw.sin(), 0.0, -yaw.cos())
}

fn is_ray_blocked(
    physics: &impl PhysicsBackend,
    origin: Vec3,
    target: Vec3,
    dist: f32,
    epsilon: f32,
) -> bool {
    if dist <= epsilon {
        return false;
    }
    let dir = (target - origin) / dist;
    physics
        .raycast(origin, dir, dist)
        .is_some_and(|hit| hit.distance < dist - epsilon)
}

fn sees_player_unobstructed(
    monster_pos: Vec3,
    player_pos: Vec3,
    player: &PlayerState,
    kind: MonsterKind,
    physics: &impl PhysicsBackend,
) -> bool {
    let eye_y = match kind {
        MonsterKind::Drone => DRONE_EYE_Y,
        MonsterKind::Stalker => STALKER_EYE_Y,
    };
    let target_y = if player.crouching { 0.65 } else { 1.1 };
    let eye = monster_pos + Vec3::new(0.0, eye_y, 0.0);
    let target = player_pos + Vec3::new(0.0, target_y, 0.0);
    let dist = (target - eye).length();
    !is_ray_blocked(physics, eye, target, dist, LOS_EPSILON_M)
}

fn nav_profile_for_kind(kind: MonsterKind) -> NavAgentProfile {
    match kind {
        MonsterKind::Drone => NavAgentProfile::Drone,
        MonsterKind::Stalker => NavAgentProfile::Stalker,
    }
}

fn alert_rank(state: AlertState) -> u8 {
    match state {
        AlertState::Dead => 0,
        AlertState::Calm => 1,
        AlertState::Suspicious => 2,
        AlertState::Searching => 3,
        AlertState::Staggered => 4,
        AlertState::Chasing => 5,
    }
}

fn horizontal_distance(a: Vec3, b: Vec3) -> f32 {
    let dx = a.x - b.x;
    let dz = a.z - b.z;
    (dx * dx + dz * dz).sqrt()
}

fn nearest_hiding_spot_to(anchor: Vec3, spots: &[Vec3]) -> Option<Vec3> {
    spots
        .iter()
        .copied()
        .filter(|spot| horizontal_distance(*spot, anchor) <= STALKER_HIDE_SEARCH_RADIUS_M)
        .min_by(|a, b| horizontal_distance(*a, anchor).total_cmp(&horizontal_distance(*b, anchor)))
}

fn next_path_waypoint(pos: Vec3, goal: Vec3, nav: &NavGrid, profile: NavAgentProfile) -> Vec3 {
    if let Some(path) = nav.find_path_within(pos, goal, profile, PATH_VISITS) {
        for wp in path {
            if horizontal_distance(pos, wp) > 0.35 {
                return wp;
            }
        }
    }
    goal
}

fn advance_with_nav_slide(pos: Vec3, delta: Vec3, nav: &NavGrid, profile: NavAgentProfile) -> Vec3 {
    let candidate = pos + delta;
    if nav.is_blocked(pos, profile) || !nav.is_blocked(candidate, profile) {
        return candidate;
    }
    let slide_x = Vec3::new(pos.x + delta.x, pos.y, pos.z);
    if delta.x.abs() > 1e-4 && !nav.is_blocked(slide_x, profile) {
        return slide_x;
    }
    let slide_z = Vec3::new(pos.x, pos.y, pos.z + delta.z);
    if delta.z.abs() > 1e-4 && !nav.is_blocked(slide_z, profile) {
        return slide_z;
    }
    pos
}

fn turn_toward(yaw: &mut f32, from: Vec3, to: Vec3, turn_rate: f32, dt: f32) {
    let dx = to.x - from.x;
    let dz = to.z - from.z;
    if dx * dx + dz * dz <= 1e-6 {
        return;
    }
    let target_yaw = (-dx).atan2(-dz);
    let mut diff = (target_yaw - *yaw) % TAU;
    if diff > PI {
        diff -= TAU;
    } else if diff < -PI {
        diff += TAU;
    }
    let max_step = turn_rate * dt;
    if diff.abs() <= max_step {
        *yaw = target_yaw;
    } else {
        *yaw += diff.signum() * max_step;
    }
}

fn sync_core_transform(
    world: &mut World,
    monster_id: EntityId,
    monster_pos: Vec3,
    monster_yaw: f32,
    kind: MonsterKind,
    alive: bool,
    name_to_id: &BTreeMap<String, EntityId>,
) {
    let Some(name) = world.names.get(&monster_id) else {
        return;
    };
    let core_name = format!("{}_core", name.0);
    let Some(&core_id) = name_to_id.get(&core_name) else {
        return;
    };
    let Some(core_tf) = world.transforms.get_mut(&core_id) else {
        return;
    };
    if alive {
        let offset = match kind {
            MonsterKind::Drone => Vec3::new(0.0, 0.45 * 1.15, 0.32 + 0.05),
            MonsterKind::Stalker => Vec3::new(0.0, 1.50 * 1.15, 0.28 + 0.05),
        };
        let rot = Quat::from_rotation_y(monster_yaw);
        core_tf.position = monster_pos + rot * offset;
        core_tf.rotation = rot;
    } else {
        core_tf.position = Vec3::new(monster_pos.x, DEAD_CORE_Y, monster_pos.z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uc_core::{FIXED_DT, MonsterIntel, RiftCategory, WorldId};
    use uc_ecs::{HidingSpot, NameTag, OilPool, Transform3D, Velocity};
    use uc_physics::RayHit;

    #[derive(Default)]
    struct MockPhysics {
        boxes: Vec<(Vec3, Vec3)>,
    }

    impl MockPhysics {
        fn with_wall(center: Vec3, half_extents: Vec3) -> Self {
            Self {
                boxes: vec![(center, half_extents)],
            }
        }
    }

    impl PhysicsBackend for MockPhysics {
        fn add_static_box(&mut self, center: Vec3, half_extents: Vec3) {
            self.boxes.push((center, half_extents));
        }

        fn add_removable_box(&mut self, _id: &str, center: Vec3, half_extents: Vec3) {
            self.boxes.push((center, half_extents));
        }

        fn remove_collider(&mut self, _id: &str) -> bool {
            false
        }

        fn add_static_cylinder(&mut self, _center: Vec3, _radius: f32, _half_height: f32) {}

        fn move_character(
            &mut self,
            foot_pos: Vec3,
            _half_height: f32,
            _radius: f32,
            desired_displacement: Vec3,
            _dt: f32,
        ) -> (Vec3, bool) {
            (foot_pos + desired_displacement, true)
        }

        fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RayHit> {
            let len = dir.length();
            if len <= f32::EPSILON {
                return None;
            }
            let n = dir / len;
            let mut closest: Option<RayHit> = None;

            for &(center, half) in &self.boxes {
                let min = center - half;
                let max = center + half;
                let mut tmin = 0.0_f32;
                let mut tmax = max_dist;
                let mut hit_normal = Vec3::ZERO;
                let mut hit = true;

                let axes = [
                    (origin.x, n.x, min.x, max.x, Vec3::X),
                    (origin.y, n.y, min.y, max.y, Vec3::Y),
                    (origin.z, n.z, min.z, max.z, Vec3::Z),
                ];
                for (orig, d, lo, hi, axis) in axes {
                    if d.abs() <= 1e-6 {
                        if orig < lo || orig > hi {
                            hit = false;
                            break;
                        }
                    } else {
                        let inv = 1.0 / d;
                        let mut t1 = (lo - orig) * inv;
                        let mut t2 = (hi - orig) * inv;
                        let mut nrm = -axis;
                        if t1 > t2 {
                            std::mem::swap(&mut t1, &mut t2);
                            nrm = axis;
                        }
                        if t1 > tmin {
                            tmin = t1;
                            hit_normal = nrm;
                        }
                        tmax = tmax.min(t2);
                        if tmin > tmax {
                            hit = false;
                            break;
                        }
                    }
                }

                if hit && tmin >= 0.0 && tmin <= max_dist {
                    let candidate = RayHit {
                        distance: tmin,
                        point: origin + n * tmin,
                        normal: hit_normal,
                    };
                    if closest.is_none_or(|c| candidate.distance < c.distance) {
                        closest = Some(candidate);
                    }
                }
            }

            closest
        }

        fn step(&mut self, _dt: f32) {}
    }

    fn spawn_player(world: &mut World, pos: Vec3, state: PlayerState) -> EntityId {
        let pid = world.spawn(Transform3D::from_translation(pos));
        world.names.insert(pid, NameTag("player".into()));
        world.velocities.insert(pid, Velocity::default());
        world.players.insert(pid, state);
        pid
    }

    fn spawn_monster(
        world: &mut World,
        name: &str,
        kind: MonsterKind,
        pos: Vec3,
        facing_yaw: f32,
        alert: AlertState,
    ) -> (EntityId, EntityId) {
        let max_hp = match kind {
            MonsterKind::Drone => 30.0,
            MonsterKind::Stalker => 250.0,
        };
        let mid = world.spawn(Transform3D::from_translation(pos));
        world.names.insert(mid, NameTag(name.into()));
        world.velocities.insert(mid, Velocity::default());
        world.monsters.insert(
            mid,
            MonsterState {
                kind,
                rift_power: RiftCategory::Scratch,
                intel: match kind {
                    MonsterKind::Drone => MonsterIntel::Drone,
                    MonsterKind::Stalker => MonsterIntel::Stalker,
                },
                hp: max_hp,
                max_hp,
                alert,
                suspicion: 0.0,
                facing_yaw,
                last_known_pos: None,
                patrol_points: Vec::new(),
                patrol_index: 0,
                stagger_timer: 0.0,
                burn_timer: 0.0,
                search_timer: 0.0,
                attack_cooldown: 0.0,
                alive: true,
                brain: Default::default(),
            },
        );
        let core_id = world.spawn(Transform3D::from_translation(pos));
        world.names.insert(core_id, NameTag(format!("{name}_core")));
        (mid, core_id)
    }

    fn open_nav_grid() -> NavGrid {
        NavGrid::new(Vec3::new(-24.0, 0.0, -24.0), Vec3::new(24.0, 5.0, 24.0))
    }

    #[test]
    fn vision_blocked_by_wall_and_reduced_by_crouch_and_lantern() {
        let cfg = VisionConfig::for_kind(MonsterKind::Drone);
        let monster_pos = Vec3::ZERO;
        // yaw = 0.0 looks along -Z.
        let lit_standing = PlayerState {
            lantern_lit: true,
            crouching: false,
            hidden_factor: 0.0,
            ..Default::default()
        };
        let unlit_crouching = PlayerState {
            lantern_lit: false,
            crouching: true,
            hidden_factor: 0.0,
            ..Default::default()
        };
        let hidden_lit = PlayerState {
            lantern_lit: true,
            crouching: true,
            hidden_factor: 1.0,
            ..Default::default()
        };

        let clear_phys = MockPhysics::default();
        // Lit standing effective range = 7.0 * 1.25 = 8.75m.
        assert!(can_see_player(
            monster_pos,
            0.0,
            Vec3::new(0.0, 0.0, -8.0),
            &lit_standing,
            &clear_phys,
            cfg
        ));
        // Unlit crouching effective range = 7.0 * 0.75 * 0.72 = 3.78m.
        assert!(!can_see_player(
            monster_pos,
            0.0,
            Vec3::new(0.0, 0.0, -4.5),
            &unlit_crouching,
            &clear_phys,
            cfg
        ));
        assert!(can_see_player(
            monster_pos,
            0.0,
            Vec3::new(0.0, 0.0, -3.2),
            &unlit_crouching,
            &clear_phys,
            cfg
        ));
        // Hidden factor shrinks range further: 7.0 * 1.25 * 0.72 * 0.35 = 2.205m.
        assert!(!can_see_player(
            monster_pos,
            0.0,
            Vec3::new(0.0, 0.0, -2.8),
            &hidden_lit,
            &clear_phys,
            cfg
        ));
        // Behind monster (outside FOV) must not be seen.
        assert!(!can_see_player(
            monster_pos,
            0.0,
            Vec3::new(0.0, 0.0, 2.0),
            &lit_standing,
            &clear_phys,
            cfg
        ));

        // Wall at z = -3.0 blocks LOS.
        let wall_phys =
            MockPhysics::with_wall(Vec3::new(0.0, 1.5, -3.0), Vec3::new(3.0, 1.5, 0.25));
        assert!(!can_see_player(
            monster_pos,
            0.0,
            Vec3::new(0.0, 0.0, -6.0),
            &lit_standing,
            &wall_phys,
            cfg
        ));
    }

    #[test]
    fn hearing_attenuated_by_wall_occlusion() {
        let sound = SoundEvent {
            origin: Vec3::new(0.0, 0.0, -10.0),
            loudness: 1.5,
        };
        let open_phys = MockPhysics::default();
        let wall_phys =
            MockPhysics::with_wall(Vec3::new(0.0, 1.5, -5.0), Vec3::new(4.0, 1.5, 0.25));

        let open_loud = heard_loudness(Vec3::ZERO, &sound, &open_phys);
        let wall_loud = heard_loudness(Vec3::ZERO, &sound, &wall_phys);
        let expected_open = 1.5 / (1.0 + 10.0 * 0.14);

        assert!((open_loud - expected_open).abs() < 1e-4);
        assert!((wall_loud - expected_open * 0.45).abs() < 1e-4);
        assert!(wall_loud < open_loud);
    }

    #[test]
    fn stalker_searches_hiding_spot_not_true_player_pos() {
        let mut world = World::new(WorldId(1));
        // Player actually fled far to the right behind a wall.
        let true_player_pos = Vec3::new(10.0, 0.0, -10.0);
        let _pid = spawn_player(
            &mut world,
            true_player_pos,
            PlayerState {
                crouching: true,
                lantern_lit: false,
                hidden_factor: 1.0,
                ..Default::default()
            },
        );
        let lkp = Vec3::new(0.0, 0.0, -3.0);
        let hide_spot_pos = Vec3::new(-4.0, 0.0, -3.0);
        let hs_id = world.spawn(Transform3D::from_translation(hide_spot_pos));
        world.hiding_spots.insert(
            hs_id,
            HidingSpot {
                cover_radius: 1.5,
                shadow_factor: 0.9,
            },
        );

        let (stalker_id, _core_id) = spawn_monster(
            &mut world,
            "stalker_1",
            MonsterKind::Stalker,
            Vec3::ZERO,
            0.0,
            AlertState::Chasing,
        );
        world.monsters.get_mut(&stalker_id).unwrap().last_known_pos = Some(lkp);
        world.monsters.get_mut(&stalker_id).unwrap().search_timer = 5.0;

        // Tall wall hides the true player position from the stalker.
        let physics = MockPhysics::with_wall(Vec3::new(4.0, 2.0, -6.0), Vec3::new(0.5, 2.0, 8.0));
        let nav = open_nav_grid();
        let scent = ScentTrail::default();

        let mut saw_sniff = false;
        let mut saw_searching = false;
        for _ in 0..150 {
            let out = step_monsters(&mut world, &physics, &nav, &[], &scent, FIXED_DT);
            if world.monsters[&stalker_id].alert == AlertState::Searching {
                saw_searching = true;
            }
            if out
                .sound_cues
                .iter()
                .any(|(cue, _)| *cue == AudioCue::MonsterSniff)
            {
                saw_sniff = true;
            }
        }

        let final_pos = world.transforms[&stalker_id].position;
        assert!(
            saw_searching,
            "stalker should transition from chasing to searching"
        );
        assert!(
            saw_sniff,
            "stalker should emit MonsterSniff while searching hiding spot"
        );
        assert!(
            final_pos.distance(hide_spot_pos) < 1.5,
            "stalker should investigate hiding spot near LKP, got {final_pos:?}"
        );
        assert!(
            final_pos.distance(true_player_pos) > 10.0,
            "stalker must not wallhack toward true player position, got {final_pos:?}"
        );
    }

    #[test]
    fn notebook_observation_unlocks_tiers() {
        let mut world = World::new(WorldId(1));
        let pid = spawn_player(
            &mut world,
            Vec3::ZERO,
            PlayerState {
                crouching: true,
                hidden_factor: 0.6,
                ..Default::default()
            },
        );
        let (_mid, _core_id) = spawn_monster(
            &mut world,
            "stalker_obs",
            MonsterKind::Stalker,
            Vec3::new(0.0, 0.0, -8.0),
            0.0,
            AlertState::Calm,
        );
        let mut notebook = MonsterNotebook::default();
        let clear_phys = MockPhysics::default();

        // Not holding observe makes no progress.
        assert_eq!(
            notebook.step_observation(&world, &clear_phys, pid, false, 0.5),
            None
        );
        assert_eq!(notebook.unlocked_count(), 0);

        // Wall blocks observation completely.
        let wall_phys =
            MockPhysics::with_wall(Vec3::new(0.0, 1.5, -4.0), Vec3::new(2.0, 1.5, 0.25));
        assert_eq!(
            notebook.step_observation(&world, &wall_phys, pid, true, 0.5),
            None
        );
        assert_eq!(notebook.max_progress(), 0.0);

        // Stealth rate is 0.32/s: 1.2s -> 0.384 (senses), 1.05s -> 0.72 (habits), 1.2s -> 1.0 (weakness).
        assert_eq!(
            notebook.step_observation(&world, &clear_phys, pid, true, 1.2),
            Some(MonsterKind::Stalker)
        );
        let entry = &notebook.entries[&MonsterKind::Stalker];
        assert!(entry.senses_unlocked);
        assert!(!entry.habits_unlocked);
        assert!(!entry.weakness_unlocked);
        assert_eq!(notebook.unlocked_count(), 1);

        notebook.step_observation(&world, &clear_phys, pid, true, 1.05);
        let entry = &notebook.entries[&MonsterKind::Stalker];
        assert!(entry.habits_unlocked);
        assert!(!entry.weakness_unlocked);

        notebook.step_observation(&world, &clear_phys, pid, true, 1.2);
        let entry = &notebook.entries[&MonsterKind::Stalker];
        assert!(entry.weakness_unlocked);
        assert!((notebook.max_progress() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn strike_kills_drone_but_only_staggers_stalker() {
        let mut world = World::new(WorldId(1));
        let pid = spawn_player(&mut world, Vec3::ZERO, PlayerState::default());
        let (drone_id, drone_core_id) = spawn_monster(
            &mut world,
            "drone_1",
            MonsterKind::Drone,
            Vec3::new(0.0, 0.0, -1.4),
            0.0,
            AlertState::Calm,
        );
        let (stalker_id, _stalker_core_id) = spawn_monster(
            &mut world,
            "stalker_1",
            MonsterKind::Stalker,
            Vec3::new(0.0, 0.0, -2.0),
            0.0,
            AlertState::Chasing,
        );

        let (hit, target, killed) = player_melee_strike(&mut world, pid, 2.5);
        assert!(hit);
        assert_eq!(target, Some(drone_id));
        assert!(killed);
        assert!(!world.monsters[&drone_id].alive);
        assert_eq!(world.monsters[&drone_id].alert, AlertState::Dead);
        assert!((world.transforms[&drone_core_id].position.y - DEAD_CORE_Y).abs() < 1e-4);

        let (hit, target, killed) = player_melee_strike(&mut world, pid, 2.5);
        assert!(hit);
        assert_eq!(target, Some(stalker_id));
        assert!(!killed);
        let stalker = &world.monsters[&stalker_id];
        assert!(stalker.alive);
        assert!((stalker.hp - 240.0).abs() < 1e-4);
        assert_eq!(stalker.alert, AlertState::Staggered);
        assert!((stalker.stagger_timer - 0.9).abs() < 1e-4);
    }

    #[test]
    fn bell_sound_lures_drone() {
        let mut world = World::new(WorldId(1));
        // Player is out of sight behind/away from the drone.
        let _pid = spawn_player(
            &mut world,
            Vec3::new(12.0, 0.0, 12.0),
            PlayerState::default(),
        );
        let (drone_id, core_id) = spawn_monster(
            &mut world,
            "drone_bell",
            MonsterKind::Drone,
            Vec3::ZERO,
            0.0,
            AlertState::Calm,
        );

        let bell_origin = Vec3::new(-6.0, 0.0, 0.0);
        let bell_sound = SoundEvent {
            origin: bell_origin,
            loudness: 1.4,
        };
        let physics = MockPhysics::default();
        let nav = open_nav_grid();
        let scent = ScentTrail::default();

        // Trigger on tick 1 with bell sound, then continue without sound so memory persists.
        step_monsters(&mut world, &physics, &nav, &[bell_sound], &scent, FIXED_DT);
        assert_eq!(world.monsters[&drone_id].alert, AlertState::Suspicious);

        for _ in 0..90 {
            step_monsters(&mut world, &physics, &nav, &[], &scent, FIXED_DT);
        }

        let pos = world.transforms[&drone_id].position;
        assert!(
            pos.distance(bell_origin) < 2.2,
            "drone should rush toward bell origin, got {pos:?}"
        );
        // Companion core follows the drone smoothly.
        let core_pos = world.transforms[&core_id].position;
        assert!(horizontal_distance(core_pos, pos) < 0.6);
    }

    #[test]
    fn fire_hazard_damages_and_dynamic_barricade_emits_smash_request() {
        let mut world = World::new(WorldId(1));
        let _pid = spawn_player(
            &mut world,
            Vec3::new(0.0, 0.0, -4.0),
            PlayerState::default(),
        );
        let (stalker_id, _core_id) = spawn_monster(
            &mut world,
            "stalker_fire",
            MonsterKind::Stalker,
            Vec3::ZERO,
            0.0,
            AlertState::Chasing,
        );
        world.monsters.get_mut(&stalker_id).unwrap().last_known_pos =
            Some(Vec3::new(0.0, 0.0, -4.0));
        world.monsters.get_mut(&stalker_id).unwrap().search_timer = 5.0;

        let oil_id = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        world.oil_pools.insert(
            oil_id,
            OilPool {
                radius: 2.5,
                ignited: true,
                burn_remaining: 5.0,
            },
        );

        let mut nav = open_nav_grid();
        nav.add_obstacle_aabb(
            "barricade_1",
            Vec3::new(-1.0, 0.0, -2.2),
            Vec3::new(1.0, 2.0, -1.8),
            true,
        );
        nav.process_dirty_tiles(usize::MAX);

        let physics = MockPhysics::default();
        let scent = ScentTrail::default();
        step_monsters(&mut world, &physics, &nav, &[], &scent, 0.1);
        assert!(world.monsters[&stalker_id].hp < 250.0);
        assert!(world.monsters[&stalker_id].burn_timer > 0.0);
        assert_eq!(world.monsters[&stalker_id].alert, AlertState::Staggered);

        // Once stagger clears, stalker attempts to smash the blocking barricade with impulse 22.0.
        world.monsters.get_mut(&stalker_id).unwrap().stagger_timer = 0.0;
        world.oil_pools.get_mut(&oil_id).unwrap().ignited = false;
        let out = step_monsters(&mut world, &physics, &nav, &[], &scent, FIXED_DT);
        assert!(
            out.smash_requests
                .iter()
                .any(|(id, imp)| id == "barricade_1" && (*imp - 22.0).abs() < 1e-4)
        );
    }

    #[test]
    fn scent_trail_decays_and_bounds_nodes() {
        let mut trail = ScentTrail::new(3);
        trail.record_player_pos(Vec3::new(0.0, 0.0, 0.0), 0.1);
        trail.record_player_pos(Vec3::new(1.0, 0.0, 0.0), 0.5);
        trail.record_player_pos(Vec3::new(2.0, 0.0, 0.0), 0.5);
        trail.record_player_pos(Vec3::new(3.0, 0.0, 0.0), 0.5);
        assert_eq!(trail.len(), 3);
        assert_eq!(
            trail.strongest_near(Vec3::new(3.0, 0.0, 0.0), 2.0),
            Some(Vec3::new(3.0, 0.0, 0.0))
        );

        trail.record_player_pos(Vec3::new(20.0, 0.0, 0.0), 30.0);
        assert_eq!(trail.len(), 1);
        assert!(trail.strongest_near(Vec3::ZERO, 5.0).is_none());

        trail.clear();
        assert!(trail.is_empty());
    }

    /// Player standing 6 m in front of a calm Stalker, in full view.
    fn stare_down() -> (World, EntityId, EntityId) {
        let mut world = World::new(WorldId(1));
        let pid = spawn_player(
            &mut world,
            Vec3::new(0.0, 0.0, -6.0),
            PlayerState::default(),
        );
        let (mid, _) = spawn_monster(
            &mut world,
            "stalker",
            MonsterKind::Stalker,
            Vec3::ZERO,
            0.0,
            AlertState::Calm,
        );
        (world, pid, mid)
    }

    #[test]
    fn being_seen_builds_up_before_a_chase() {
        let (mut world, _pid, mid) = stare_down();
        let (phys, nav, scent) = (
            MockPhysics::default(),
            open_nav_grid(),
            ScentTrail::default(),
        );
        step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
        assert_eq!(
            world.monsters[&mid].alert,
            AlertState::Calm,
            "one glance is not a chase"
        );

        let mut ticks = 1;
        while world.monsters[&mid].alert != AlertState::Chasing {
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
            ticks += 1;
            assert!(ticks < 240, "never committed to a chase");
        }
        assert!(ticks > 45, "chase began after only {ticks} ticks");
    }

    #[test]
    fn slipping_away_during_the_reaction_avoids_the_chase() {
        let (mut world, pid, mid) = stare_down();
        let (phys, nav, scent) = (
            MockPhysics::default(),
            open_nav_grid(),
            ScentTrail::default(),
        );
        while world.monsters[&mid].suspicion < NOTICE_SPOTTED {
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
        }
        world.transforms.get_mut(&pid).unwrap().position = Vec3::new(15.0, 0.0, 15.0);
        for _ in 0..60 {
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
            assert_ne!(world.monsters[&mid].alert, AlertState::Chasing);
        }
        assert_ne!(
            world.monsters[&mid].alert,
            AlertState::Calm,
            "it should still go and look"
        );
    }

    #[test]
    fn notice_rate_rewards_stealth() {
        let cfg = VisionConfig::for_kind(MonsterKind::Stalker);
        let base = PlayerState::default();
        let rate = |p: &PlayerState, speed: f32| notice_rate(p, speed, 2.0, 0.0, false, cfg);
        let sprint = PlayerState {
            sprinting: true,
            ..base.clone()
        };
        let crouch = PlayerState {
            crouching: true,
            ..base.clone()
        };
        let covered = PlayerState {
            crouching: true,
            lantern_lit: false,
            hidden_factor: 0.8,
            ..base.clone()
        };
        assert!(rate(&sprint, 6.0) > rate(&base, 3.8));
        assert!(rate(&base, 3.8) > rate(&crouch, 1.9));
        assert!(rate(&crouch, 1.9) > rate(&covered, 1.9));
        // Motionless in the dark a whole search can pass a step away.
        assert!(rate(&covered, 0.0) * SEARCH_DURATION_S * 1.4 < NOTICE_SPOTTED);
    }

    #[test]
    fn attacks_wind_up_and_can_be_dodged() {
        for dodge in [false, true] {
            let mut world = World::new(WorldId(1));
            let pid = spawn_player(
                &mut world,
                Vec3::new(0.0, 0.0, -1.2),
                PlayerState::default(),
            );
            let (mid, _) = spawn_monster(
                &mut world,
                "stalker",
                MonsterKind::Stalker,
                Vec3::ZERO,
                0.0,
                AlertState::Chasing,
            );
            let (phys, nav, scent) = (
                MockPhysics::default(),
                open_nav_grid(),
                ScentTrail::default(),
            );
            let (mut damage, mut dodged, mut first_hit) = (0.0, 0, 0);
            for tick in 1..=50 {
                let out = step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
                if out.player_damage > 0.0 && damage == 0.0 {
                    first_hit = tick;
                }
                damage += out.player_damage;
                dodged += out.attacks_dodged;
                if dodge && world.monsters[&mid].brain.attack_windup > 0.0 {
                    // Walk straight back at normal walking speed.
                    world.transforms.get_mut(&pid).unwrap().position.z -= 3.8 * FIXED_DT;
                }
            }
            if dodge {
                assert_eq!((damage, dodged), (0.0, 1));
            } else {
                assert_eq!(damage, 35.0);
                assert!(
                    (24..=48).contains(&first_hit),
                    "wind-up of {first_hit} ticks"
                );
            }
        }
    }

    #[test]
    fn body_stays_where_it_fell_then_disappears() {
        let (mut world, _pid, mid) = stare_down();
        let (phys, nav, scent) = (
            MockPhysics::default(),
            open_nav_grid(),
            ScentTrail::default(),
        );
        kill_monster(world.monsters.get_mut(&mid).unwrap());
        for _ in 0..120 {
            let out = step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
            assert_eq!(out.player_damage, 0.0);
        }
        assert_eq!(world.transforms[&mid].position, Vec3::ZERO);
        for _ in 0..60 {
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
        }
        assert!(world.transforms[&mid].position.y < -10.0);
    }

    #[test]
    fn ambush_from_behind_hurts_far_more_and_knowledge_adds_to_it() {
        let strike = |yaw: f32, known: bool| {
            let (mut world, pid, mid) = stare_down();
            world.transforms.get_mut(&pid).unwrap().position = Vec3::new(0.0, 0.0, -1.5);
            world.players.get_mut(&pid).unwrap().yaw = PI;
            world.monsters.get_mut(&mid).unwrap().facing_yaw = yaw;
            let mut notebook = MonsterNotebook::default();
            notebook.entries.insert(
                MonsterKind::Stalker,
                MonsterKnowledge {
                    weakness_unlocked: known,
                    ..Default::default()
                },
            );
            let out = strike_monster(&mut world, pid, 2.2, &notebook);
            assert_eq!(out.target, Some(mid));
            assert!(out.staggered);
            250.0 - world.monsters[&mid].hp
        };
        let (face, back) = (strike(0.0, false), strike(PI, false));
        assert!(back > face * 5.0, "face {face}, back {back}");
        assert!(strike(0.0, true) > face);
        assert!(strike(PI, true) > back);
    }

    #[test]
    fn stalker_cannot_be_stagger_locked() {
        let (mut world, pid, mid) = stare_down();
        world.transforms.get_mut(&pid).unwrap().position = Vec3::new(0.0, 0.0, -1.5);
        world.players.get_mut(&pid).unwrap().yaw = PI;
        world.monsters.get_mut(&mid).unwrap().alert = AlertState::Chasing;
        let (phys, nav, scent) = (
            MockPhysics::default(),
            open_nav_grid(),
            ScentTrail::default(),
        );
        let notebook = MonsterNotebook::default();
        assert!(strike_monster(&mut world, pid, 3.0, &notebook).staggered);
        for _ in 0..70 {
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
        }
        assert_ne!(world.monsters[&mid].alert, AlertState::Staggered);
        let again = strike_monster(&mut world, pid, 3.0, &notebook);
        assert!(again.target.is_some() && !again.staggered);
    }

    #[test]
    fn loud_noise_pulls_a_drone_off_a_chase() {
        let mut world = World::new(WorldId(1));
        spawn_player(
            &mut world,
            Vec3::new(0.0, 0.0, -6.0),
            PlayerState::default(),
        );
        let (mid, _) = spawn_monster(
            &mut world,
            "drone",
            MonsterKind::Drone,
            Vec3::ZERO,
            0.0,
            AlertState::Chasing,
        );
        let (phys, nav, scent) = (
            MockPhysics::default(),
            open_nav_grid(),
            ScentTrail::default(),
        );
        let bell = SoundEvent {
            origin: Vec3::new(6.0, 0.0, 0.0),
            loudness: 2.6,
        };
        step_monsters(&mut world, &phys, &nav, &[bell], &scent, FIXED_DT);
        for _ in 0..90 {
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
            assert_ne!(world.monsters[&mid].alert, AlertState::Chasing);
        }
        assert!(world.transforms[&mid].position.x > 3.0);
    }

    #[test]
    fn blow_lands_on_the_tick_the_windup_reaches_zero() {
        for (kind, full, ticks) in [
            (MonsterKind::Drone, DRONE_ATTACK_WINDUP_S, 27),
            (MonsterKind::Stalker, STALKER_ATTACK_WINDUP_S, 39),
        ] {
            let mut world = World::new(WorldId(1));
            spawn_player(
                &mut world,
                Vec3::new(0.0, 0.0, -1.0),
                PlayerState::default(),
            );
            let (mid, _) =
                spawn_monster(&mut world, "m", kind, Vec3::ZERO, 0.0, AlertState::Chasing);
            let (phys, nav, scent) = (
                MockPhysics::default(),
                open_nav_grid(),
                ScentTrail::default(),
            );
            step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
            assert_eq!(world.monsters[&mid].brain.attack_windup, full);
            assert_eq!(world.monsters[&mid].brain.attack_windup_total, full);
            let mut taken = 0;
            loop {
                let out = step_monsters(&mut world, &phys, &nav, &[], &scent, FIXED_DT);
                taken += 1;
                let brain = world.monsters[&mid].brain;
                assert_eq!(out.player_damage > 0.0, brain.attack_windup == 0.0);
                if out.player_damage > 0.0 {
                    assert_eq!(brain.attack_recovery, ATTACK_RECOVERY_S);
                    break;
                }
            }
            assert!(
                (ticks..=ticks + 1).contains(&taken),
                "{kind:?} landed after {taken}"
            );
            println!("{kind:?} lands {taken} ticks after the wind-up starts");
        }
    }
}
