//! Honest monster senses (sight, hearing, scent), Notebook observation, and AI.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use serde::{Deserialize, Serialize};
use uc_core::{AlertState, AudioCue, EntityId, MonsterKind, Quat, Vec3};
use uc_ecs::{PlayerState, World};
use uc_nav::{NavAgentProfile, NavGrid};
use uc_physics::PhysicsBackend;

const LOS_EPSILON_M: f32 = 0.35;
const OBSERVE_RANGE_M: f32 = 18.0;
const OBSERVE_RATE_NORMAL: f32 = 0.55;
const OBSERVE_RATE_STEALTH: f32 = 0.95;

const DRONE_EYE_Y: f32 = 0.75;
const STALKER_EYE_Y: f32 = 2.2;
const DRONE_HEAR_THRESHOLD: f32 = 0.16;
const STALKER_HEAR_THRESHOLD: f32 = 0.22;
const STALKER_SCENT_RANGE_M: f32 = 5.5;
const STALKER_HIDE_SEARCH_RADIUS_M: f32 = 16.0;

const OIL_FIRE_DPS: f32 = 18.0;
const OIL_FIRE_STAGGER_S: f32 = 0.25;
const SEARCH_DURATION_S: f32 = 5.0;
const CHASE_LOST_LOS_GRACE_S: f32 = 1.5;
const SNIFF_INTERVAL_S: f32 = 1.6;

const SCENT_DEFAULT_MAX_NODES: usize = 32;
const SCENT_SPAWN_INTERVAL_S: f32 = 0.45;
const SCENT_MIN_SPACING_M: f32 = 0.75;
const SCENT_DECAY_PER_SEC: f32 = 0.04;

const MELEE_DRONE_DAMAGE: f32 = 60.0;
const MELEE_STALKER_DAMAGE: f32 = 10.0;
const MELEE_STALKER_STAGGER_S: f32 = 0.9;

const STALKER_SMASH_IMPULSE: f32 = 22.0;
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

    let lantern_mult = if player.lantern_lit { 1.25 } else { 0.75 };
    let crouch_mult = if player.crouching { 0.72 } else { 1.0 };
    let hidden_mult = 1.0 - 0.65 * player.hidden_factor.clamp(0.0, 1.0);
    let effective_range = cfg.range * lantern_mult * crouch_mult * hidden_mult;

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
pub fn heard_loudness(
    monster_pos: Vec3,
    sound: &SoundEvent,
    physics: &impl PhysicsBackend,
) -> f32 {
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
        let mut best: Option<(f32, f32, Vec3)> = None;
        for node in &self.nodes {
            if node.strength <= 0.05 {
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

        let mut closest: Option<(f32, MonsterKind)> = None;
        for (mid, monster) in &world.monsters {
            if !monster.alive {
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
    pub highest_alert: AlertState,
    pub nearest_monster_dist: f32,
}

impl Default for AiStepOutput {
    fn default() -> Self {
        Self {
            sound_cues: Vec::new(),
            smash_requests: Vec::new(),
            player_damage: 0.0,
            highest_alert: AlertState::Calm,
            nearest_monster_dist: f32::INFINITY,
        }
    }
}

/// Advances all live monsters deterministically using honest senses, fire hazards,
/// tiled `NavGrid` pathfinding, and hiding-spot searches without wallhack knowledge.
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
        Some((tf.position, state))
    });

    let ignited_pools: Vec<(Vec3, f32)> = world
        .oil_pools
        .iter()
        .filter(|(_, pool)| pool.ignited)
        .filter_map(|(eid, pool)| world.transforms.get(eid).map(|tf| (tf.position, pool.radius)))
        .collect();

    let hiding_spots: Vec<Vec3> = world
        .hiding_spots
        .keys()
        .filter_map(|eid| world.transforms.get(eid).map(|tf| tf.position))
        .collect();

    let name_to_id: BTreeMap<String, EntityId> = world
        .names
        .iter()
        .map(|(eid, name)| (name.0.clone(), *eid))
        .collect();

    let monster_ids: Vec<EntityId> = world.monsters.keys().copied().collect();

    for mid in monster_ids {
        let (mut monster, mut tf, mut vel) = match (
            world.monsters.get(&mid).cloned(),
            world.transforms.get(&mid).copied(),
            world.velocities.get(&mid).copied(),
        ) {
            (Some(m), Some(t), Some(v)) => (m, t, v),
            (Some(m), Some(t), None) => (m, t, uc_ecs::Velocity::default()),
            _ => continue,
        };

        if !monster.alive {
            vel.0 = Vec3::ZERO;
            world.velocities.insert(mid, vel);
            sync_core_transform(
                world,
                mid,
                tf.position,
                monster.facing_yaw,
                monster.kind,
                false,
                &name_to_id,
            );
            continue;
        }

        if let Some((player_pos, _)) = &player_info {
            let pdist = player_pos.distance(tf.position);
            output.nearest_monster_dist = output.nearest_monster_dist.min(pdist);
        }

        let was_staggered = monster.stagger_timer > 0.0;
        monster.stagger_timer = (monster.stagger_timer - dt).max(0.0);
        monster.attack_cooldown = (monster.attack_cooldown - dt).max(0.0);
        monster.burn_timer = (monster.burn_timer - dt).max(0.0);

        let in_fire = ignited_pools.iter().any(|(pool_pos, radius)| {
            let dx = tf.position.x - pool_pos.x;
            let dz = tf.position.z - pool_pos.z;
            let dy = (tf.position.y - pool_pos.y).abs();
            dx * dx + dz * dz <= radius * radius && dy <= 2.5
        });

        if in_fire {
            monster.hp = (monster.hp - OIL_FIRE_DPS * dt).max(0.0);
            monster.burn_timer = 1.0;
            if !was_staggered {
                monster.stagger_timer = monster.stagger_timer.max(OIL_FIRE_STAGGER_S);
            }
            if monster.hp <= 0.0 {
                monster.alive = false;
                monster.alert = AlertState::Dead;
                vel.0 = Vec3::ZERO;
                world.monsters.insert(mid, monster.clone());
                world.velocities.insert(mid, vel);
                sync_core_transform(
                    world,
                    mid,
                    tf.position,
                    monster.facing_yaw,
                    monster.kind,
                    false,
                    &name_to_id,
                );
                continue;
            }
        }

        let profile = nav_profile_for_kind(monster.kind);
        let vis_cfg = VisionConfig::for_kind(monster.kind);
        let sees_player = player_info.as_ref().is_some_and(|(p_pos, p_state)| {
            can_see_player(tf.position, monster.facing_yaw, *p_pos, p_state, physics, vis_cfg)
        });

        let hear_threshold = match monster.kind {
            MonsterKind::Drone => DRONE_HEAR_THRESHOLD,
            MonsterKind::Stalker => STALKER_HEAR_THRESHOLD,
        };
        let mut loudest_sound: Option<(f32, Vec3)> = None;
        for sound in sounds {
            let eff = heard_loudness(tf.position, sound, physics);
            if eff >= hear_threshold && loudest_sound.is_none_or(|(best, _)| eff > best) {
                loudest_sound = Some((eff, sound.origin));
            }
        }

        let scent_pos = if monster.kind == MonsterKind::Stalker
            && monster.alert != AlertState::Chasing
            && monster.alert != AlertState::Searching
        {
            scent.strongest_near(tf.position, STALKER_SCENT_RANGE_M)
        } else {
            None
        };

        if monster.stagger_timer > 0.0 {
            monster.alert = AlertState::Staggered;
            vel.0 = Vec3::ZERO;
        } else {
            if monster.alert == AlertState::Staggered {
                if sees_player {
                    monster.alert = AlertState::Chasing;
                } else if monster.last_known_pos.is_some() {
                    monster.alert = AlertState::Searching;
                    monster.search_timer = SEARCH_DURATION_S;
                } else {
                    monster.alert = AlertState::Calm;
                }
            }

            if sees_player && let Some((player_pos, _)) = &player_info {
                let was_chasing = monster.alert == AlertState::Chasing;
                monster.alert = AlertState::Chasing;
                monster.last_known_pos = Some(*player_pos);
                monster.suspicion = 1.0;
                monster.search_timer = SEARCH_DURATION_S;
                if !was_chasing {
                    output.sound_cues.push((AudioCue::MonsterGrowl, tf.position));
                }
            } else if let Some((eff, sound_origin)) = loudest_sound {
                let was_calm = monster.alert == AlertState::Calm;
                monster.last_known_pos = Some(sound_origin);
                if monster.alert != AlertState::Chasing {
                    monster.alert = AlertState::Suspicious;
                    monster.suspicion = (monster.suspicion + eff).clamp(0.4, 1.0);
                    monster.search_timer = match monster.kind {
                        MonsterKind::Drone => 4.5,
                        MonsterKind::Stalker => SEARCH_DURATION_S,
                    };
                    if was_calm {
                        output.sound_cues.push((AudioCue::MonsterGrowl, tf.position));
                    }
                }
            } else if let Some(trail_pos) = scent_pos {
                if monster.alert == AlertState::Calm {
                    monster.alert = AlertState::Suspicious;
                    monster.last_known_pos = Some(trail_pos);
                    monster.suspicion = monster.suspicion.max(0.35);
                    monster.search_timer = 4.0;
                } else if monster.alert == AlertState::Suspicious
                    && monster.last_known_pos.is_none()
                {
                    monster.last_known_pos = Some(trail_pos);
                }
            }

            let mut move_target: Option<(Vec3, f32)> = None;
            let mut should_check_smash = false;

            match monster.alert {
                AlertState::Staggered | AlertState::Dead => {
                    vel.0 = Vec3::ZERO;
                }
                AlertState::Chasing => {
                    should_check_smash = true;
                    let target = monster.last_known_pos.unwrap_or(tf.position);
                    let chase_speed = match monster.kind {
                        MonsterKind::Drone => 4.1,
                        MonsterKind::Stalker => 4.35,
                    };
                    let attack_range = match monster.kind {
                        MonsterKind::Drone => 1.3,
                        MonsterKind::Stalker => 1.7,
                    };

                    let mut attacked_or_holding = false;
                    if let Some((player_pos, p_state)) = &player_info {
                        let p_dist = tf.position.distance(*player_pos);
                        if p_dist <= attack_range && sees_player_unobstructed(
                            tf.position,
                            *player_pos,
                            p_state,
                            monster.kind,
                            physics,
                        ) {
                            attacked_or_holding = true;
                            turn_toward(&mut monster.facing_yaw, tf.position, *player_pos, monster.kind, dt);
                            if monster.attack_cooldown <= 0.0 {
                                let (dmg, cooldown) = match monster.kind {
                                    MonsterKind::Drone => (16.0, 1.2),
                                    MonsterKind::Stalker => (35.0, 1.3),
                                };
                                output.player_damage += dmg;
                                monster.attack_cooldown = cooldown;
                                output.sound_cues.push((AudioCue::PlayerHit, *player_pos));
                            }
                            vel.0 = Vec3::ZERO;
                        }
                    }

                    if !sees_player {
                        monster.search_timer = (monster.search_timer - dt).max(0.0);
                        let dist_to_lkp = horizontal_distance(tf.position, target);
                        if dist_to_lkp <= 0.85
                            || monster.search_timer <= SEARCH_DURATION_S - CHASE_LOST_LOS_GRACE_S
                        {
                            monster.alert = AlertState::Searching;
                            monster.search_timer = SEARCH_DURATION_S;
                            if monster.kind == MonsterKind::Stalker {
                                output.sound_cues.push((AudioCue::MonsterSniff, tf.position));
                            }
                        }
                    }

                    if !attacked_or_holding && monster.alert == AlertState::Chasing {
                        move_target = Some((target, chase_speed));
                    }
                }
                AlertState::Searching => {
                    should_check_smash = true;
                    let prev_search_timer = monster.search_timer;
                    monster.search_timer = (monster.search_timer - dt).max(0.0);
                    let search_speed = match monster.kind {
                        MonsterKind::Drone => 2.2,
                        MonsterKind::Stalker => 2.1,
                    };

                    if let Some(lkp) = monster.last_known_pos {
                        let search_target = if monster.kind == MonsterKind::Stalker {
                            nearest_hiding_spot_to(lkp, &hiding_spots).unwrap_or(lkp)
                        } else {
                            lkp
                        };
                        let dist_to_target = horizontal_distance(tf.position, search_target);
                        if dist_to_target <= 1.8
                            && monster.kind == MonsterKind::Stalker
                            && (prev_search_timer / SNIFF_INTERVAL_S).floor()
                                != (monster.search_timer / SNIFF_INTERVAL_S).floor()
                        {
                            output.sound_cues.push((AudioCue::MonsterSniff, tf.position));
                        }
                        if dist_to_target > 0.75 {
                            move_target = Some((search_target, search_speed));
                        } else {
                            vel.0 = Vec3::ZERO;
                        }
                    }

                    if monster.search_timer <= 0.0 {
                        monster.alert = AlertState::Calm;
                        monster.last_known_pos = None;
                        monster.suspicion = 0.0;
                    }
                }
                AlertState::Suspicious => {
                    monster.search_timer = (monster.search_timer - dt).max(0.0);
                    let investigate_speed = match monster.kind {
                        MonsterKind::Drone => 3.0,
                        MonsterKind::Stalker => 2.4,
                    };
                    if let Some(lkp) = monster.last_known_pos {
                        let dist_to_lkp = horizontal_distance(tf.position, lkp);
                        if dist_to_lkp <= 0.9 {
                            monster.alert = AlertState::Searching;
                            monster.search_timer = match monster.kind {
                                MonsterKind::Drone => 3.5,
                                MonsterKind::Stalker => SEARCH_DURATION_S,
                            };
                            if monster.kind == MonsterKind::Stalker {
                                output.sound_cues.push((AudioCue::MonsterSniff, tf.position));
                            }
                            vel.0 = Vec3::ZERO;
                        } else {
                            move_target = Some((lkp, investigate_speed));
                        }
                    } else {
                        monster.alert = AlertState::Calm;
                    }

                    if monster.alert == AlertState::Suspicious && monster.search_timer <= 0.0 {
                        monster.alert = AlertState::Calm;
                        monster.last_known_pos = None;
                    }
                }
                AlertState::Calm => {
                    monster.suspicion = (monster.suspicion - 0.15 * dt).max(0.0);
                    let patrol_speed = match monster.kind {
                        MonsterKind::Drone => 1.7,
                        MonsterKind::Stalker => 1.5,
                    };
                    if !monster.patrol_points.is_empty() {
                        let count = monster.patrol_points.len();
                        let mut idx = monster.patrol_index % count;
                        if horizontal_distance(tf.position, monster.patrol_points[idx]) <= 0.6 {
                            idx = (idx + 1) % count;
                            monster.patrol_index = idx;
                        }
                        move_target = Some((monster.patrol_points[idx], patrol_speed));
                    } else {
                        vel.0 = Vec3::ZERO;
                    }
                }
            }

            if let Some((goal, speed)) = move_target {
                if should_check_smash
                    && let Some(obs_id) = nav.blocking_dynamic_obstacle(tf.position, goal, profile)
                {
                    let impulse = match monster.kind {
                        MonsterKind::Stalker => STALKER_SMASH_IMPULSE,
                        MonsterKind::Drone => DRONE_SMASH_IMPULSE,
                    };
                    output.smash_requests.push((obs_id, impulse));
                }

                let waypoint = next_path_waypoint(tf.position, goal, nav, profile);
                let delta = Vec3::new(waypoint.x - tf.position.x, 0.0, waypoint.z - tf.position.z);
                let flat_len = delta.length();
                if flat_len > 1e-3 {
                    let dir = delta / flat_len;
                    let step_len = (speed * dt).min(flat_len);
                    let next_pos = advance_with_nav_slide(
                        tf.position,
                        dir * step_len,
                        nav,
                        profile,
                    );
                    let moved = next_pos - tf.position;
                    vel.0 = if dt > 1e-6 { moved / dt } else { Vec3::ZERO };
                    tf.position = next_pos;
                    turn_toward(&mut monster.facing_yaw, Vec3::ZERO, dir, monster.kind, dt);
                } else {
                    vel.0 = Vec3::ZERO;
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

/// Resolves a player melee strike against the closest live monster in front within `max_range`.
/// Returns `(hit_something, target_id, killed)`.
pub fn player_melee_strike(
    world: &mut World,
    player_id: EntityId,
    max_range: f32,
) -> (bool, Option<EntityId>, bool) {
    let (player_pos, player_yaw) = match (
        world.transforms.get(&player_id).copied(),
        world.players.get(&player_id),
    ) {
        (Some(tf), Some(p)) => (tf.position, p.yaw),
        _ => return (false, None, false),
    };
    let forward = forward_from_yaw(player_yaw);

    let mut closest: Option<(f32, EntityId)> = None;
    for (mid, monster) in &world.monsters {
        if !monster.alive {
            continue;
        }
        let Some(m_tf) = world.transforms.get(mid) else {
            continue;
        };
        let to_monster = m_tf.position - player_pos;
        let flat = Vec3::new(to_monster.x, 0.0, to_monster.z);
        let dist = flat.length();
        if dist > max_range {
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
        return (false, None, false);
    };

    let Some(mut monster) = world.monsters.get(&target_id).cloned() else {
        return (false, None, false);
    };
    let mut killed = false;
    match monster.kind {
        MonsterKind::Drone => {
            monster.hp = (monster.hp - MELEE_DRONE_DAMAGE).max(0.0);
            if monster.hp <= 0.0 {
                monster.alive = false;
                monster.alert = AlertState::Dead;
                killed = true;
            }
        }
        MonsterKind::Stalker => {
            monster.hp = (monster.hp - MELEE_STALKER_DAMAGE).max(0.0);
            monster.stagger_timer = monster.stagger_timer.max(MELEE_STALKER_STAGGER_S);
            if monster.hp <= 0.0 {
                monster.alive = false;
                monster.alert = AlertState::Dead;
                killed = true;
            } else {
                monster.alert = AlertState::Staggered;
            }
        }
    }

    let m_pos = world
        .transforms
        .get(&target_id)
        .map(|tf| tf.position)
        .unwrap_or(Vec3::ZERO);
    let m_yaw = monster.facing_yaw;
    let m_kind = monster.kind;
    let m_alive = monster.alive;
    world.monsters.insert(target_id, monster);

    if killed {
        let name_to_id: BTreeMap<String, EntityId> = world
            .names
            .iter()
            .map(|(eid, name)| (name.0.clone(), *eid))
            .collect();
        sync_core_transform(world, target_id, m_pos, m_yaw, m_kind, m_alive, &name_to_id);
    }

    (true, Some(target_id), killed)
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
        .min_by(|a, b| {
            horizontal_distance(*a, anchor).total_cmp(&horizontal_distance(*b, anchor))
        })
}

fn next_path_waypoint(
    pos: Vec3,
    goal: Vec3,
    nav: &NavGrid,
    profile: NavAgentProfile,
) -> Vec3 {
    if let Some(path) = nav.find_path(pos, goal, profile) {
        for wp in path {
            if horizontal_distance(pos, wp) > 0.35 {
                return wp;
            }
        }
    }
    goal
}

fn advance_with_nav_slide(
    pos: Vec3,
    delta: Vec3,
    nav: &NavGrid,
    profile: NavAgentProfile,
) -> Vec3 {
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

fn turn_toward(
    yaw: &mut f32,
    from: Vec3,
    to: Vec3,
    kind: MonsterKind,
    dt: f32,
) {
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
    let turn_rate = match kind {
        MonsterKind::Drone => 8.0,
        MonsterKind::Stalker => 6.0,
    };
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
    use uc_ecs::{HidingSpot, MonsterState, NameTag, OilPool, Transform3D, Velocity};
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
        let wall_phys = MockPhysics::with_wall(Vec3::new(0.0, 1.5, -3.0), Vec3::new(3.0, 1.5, 0.25));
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
        let wall_phys = MockPhysics::with_wall(Vec3::new(0.0, 1.5, -5.0), Vec3::new(4.0, 1.5, 0.25));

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
        assert!(saw_searching, "stalker should transition from chasing to searching");
        assert!(saw_sniff, "stalker should emit MonsterSniff while searching hiding spot");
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
        let wall_phys = MockPhysics::with_wall(Vec3::new(0.0, 1.5, -4.0), Vec3::new(2.0, 1.5, 0.25));
        assert_eq!(
            notebook.step_observation(&world, &wall_phys, pid, true, 0.5),
            None
        );
        assert_eq!(notebook.max_progress(), 0.0);

        // Stealth rate is 0.95/s: 0.4s -> 0.38 (senses), 0.35s -> 0.7125 (habits), 0.4s -> 1.0 (weakness).
        assert_eq!(
            notebook.step_observation(&world, &clear_phys, pid, true, 0.4),
            Some(MonsterKind::Stalker)
        );
        let entry = &notebook.entries[&MonsterKind::Stalker];
        assert!(entry.senses_unlocked);
        assert!(!entry.habits_unlocked);
        assert!(!entry.weakness_unlocked);
        assert_eq!(notebook.unlocked_count(), 1);

        notebook.step_observation(&world, &clear_phys, pid, true, 0.35);
        let entry = &notebook.entries[&MonsterKind::Stalker];
        assert!(entry.habits_unlocked);
        assert!(!entry.weakness_unlocked);

        notebook.step_observation(&world, &clear_phys, pid, true, 0.4);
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
        let _pid = spawn_player(&mut world, Vec3::new(0.0, 0.0, -4.0), PlayerState::default());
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
}
