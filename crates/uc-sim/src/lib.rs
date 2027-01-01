//! Integrated UniqueCore Stage 1 simulation session (`Stage1Session`) and
//! deterministic autonomous proving-ground bot (`run_stage1_bot`).

use std::collections::{BTreeMap, VecDeque};

pub mod doors;
pub mod imprint;
mod life;
pub mod prologue;
pub use doors::Door;
pub use imprint::{Imprint, ImprintAxis, ImprintReading};
pub use prologue::{
    BotRoute, GuidedReport, Pace, PrologueBotReport, PrologueSession, run_guided_bot, run_guided_bot_watched, run_guided_bot_from,
    run_prologue_bot, run_prologue_bot_via,
};

use serde::{Deserialize, Serialize};
use uc_ai::{
    MonsterNotebook, ScentTrail, SoundEvent, is_unaware_from_behind, kill_monster, step_monsters,
    strike_monster,
};
use uc_audio::AudioSink;
use uc_core::{
    AlertState, AudioCue, DeterministicRng, EntityId, FIXED_DT, GameOutcome, KillMethod, Locale,
    MonsterKind, MusicState, RunSeed, Vec3, VisualEvent, VisualEventKind, WorldId,
};
use uc_destruct::{CausalSource, DestructionJournal, DestructionRuntime, SupportGraph};
use uc_ecs::{
    BellDecoy, InputFrame, NameTag, PointLight, PrimitiveMesh, RemnantPickup, SurfaceStyle,
    Transform3D, World,
};
use uc_loot::LootInventory;
use uc_nav::{NavAgentProfile, NavGrid};
use uc_physics::{PhysicsBackend, RapierPhysics, SpringCamera, step_player_movement};
use uc_ui::HudState;
use uc_world::{WorldSpec, instantiate_world};

const STRIKE_STAMINA: f32 = 14.0;
/// The arm swings this long before the bell leaves the hand.
const BELL_WINDUP_S: f32 = 0.12;
const STRIKE_COOLDOWN_S: f32 = 0.5;
const STRIKE_RANGE_M: f32 = 2.2;
/// A strike pressed this long before it is possible still happens.
const STRIKE_BUFFER_S: f32 = 0.15;
/// Damage of a falling trap. It only reaches the core of a monster whose weakness is known.
const CRUSH_DAMAGE: f32 = 160.0;
const CRUSH_KNOWN_MULT: f32 = 2.0;
const CRUSH_STAGGER_S: f32 = 3.0;
/// Nothing hunting for this long, then wounds close, but only up to a part of full health.
const REGEN_DELAY_S: f32 = 4.0;
const REGEN_PER_SEC: f32 = 5.0;
const REGEN_CEILING: f32 = 0.6;
/// Standing in burning oil: a moment to step out, then it hurts.
const FIRE_GRACE_S: f32 = 0.5;
const FIRE_DAMAGE_PER_SEC: f32 = 14.0;
/// Interact ranges in the horizontal plane.
const ROPE_REACH_M: f32 = 3.6;
const PICKUP_REACH_M: f32 = 2.8;
const POOL_REACH_BEYOND_EDGE_M: f32 = 1.6;
const OIL_BURN_S: f32 = 10.0;
const NEAR_MONSTER_M: f32 = 15.0;
const NOTEBOOK_PAGE_S: f32 = 5.0;
const THREAT_GOAL_HOLD_S: f32 = 1.5;
const KILL_FLOOR_Y: f32 = -4.0;
/// Whatever hangs at least this high above a floor is not in anybody's way.
const DOORWAY_M: f32 = 2.05;

/// Structured telemetry report emitted by [`run_stage1_bot`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BotReport {
    pub world: String,
    pub seed: u64,
    pub victory: bool,
    pub defeated: bool,
    pub ticks: u64,
    pub final_hash: String,
    pub monsters_observed: u32,
    pub traps_triggered: u32,
    pub barricades_smashed: u32,
    pub monsters_killed: u32,
    pub remnants_dropped: u32,
    pub remnants_collected: u32,
    pub cores_absorbed: u32,
    pub final_health: f32,
    /// How this run was played, on the ten Imprint axes.
    pub imprint: Vec<ImprintReading>,
    pub final_player_pos: [f32; 3],
}

/// Complete Stage 1 deterministic simulation session driving all Phase 1 systems.
pub struct Stage1Session {
    pub spec: WorldSpec,
    pub seed: RunSeed,
    pub world: World,
    pub physics: RapierPhysics,
    pub nav: NavGrid,
    pub support_graph: SupportGraph,
    pub destruct_runtime: DestructionRuntime,
    pub journal: DestructionJournal,
    pub notebook: MonsterNotebook,
    pub loot: LootInventory,
    pub scent: ScentTrail,
    pub rng: DeterministicRng,
    pub camera: SpringCamera,
    pub hud: HudState,
    pub outcome: GameOutcome,
    pub tick: u64,
    pub traps_triggered: u32,
    pub barricades_smashed: u32,
    pub monsters_killed: u32,
    pub remnants_dropped: u32,
    /// Ten-axis record of how the player plays.
    pub imprint: Imprint,
    /// Freezes monsters and hazards and keeps the player from harm (used during dialogue).
    pub threats_paused: bool,
    /// Health regained per second is multiplied by this (Medic background).
    pub regen_mult: f32,
    /// Footstep loudness is multiplied by this (Courier background).
    pub footstep_mult: f32,
    /// Counts blows given and taken, so presentation can add shake and flash. Not simulated on.
    pub impact_seq: u32,
    /// Strength of the latest blow, `0..1`.
    pub impact_power: f32,
    /// The latest happenings, oldest first, for the camera and the effects. Not simulated on.
    pub visual_events: VecDeque<VisualEvent>,
    /// How many visual events there have been; equals `seq` of the newest one.
    pub visual_event_count: u32,
    /// Doors, in the order of `spec.doors`.
    pub doors: Vec<Door>,
    stalker_stride: f32,
    footstep_timer: f32,
    strike_buffer: f32,
    safe_timer: f32,
    fire_exposure: f32,
    last_ground: Vec3,
    bell_thrown: bool,
    // Presentation only, never read by the simulation.
    notebook_page: Option<MonsterKind>,
    notebook_page_timer: f32,
    /// Damage from something in the story, such as a claw through a hatch. Dealt next tick.
    pub(crate) scripted_hurt: f32,
    /// Time until the bell in the hand flies. Zero when there is none.
    bell_windup: f32,
    /// What the music does while nothing hunts the player.
    pub(crate) calm_mood: MusicState,
    threat_goal: Option<&'static str>,
    threat_goal_timer: f32,
    pending_sounds: Vec<SoundEvent>,
    /// Tracks entity names killed by specific trap causes during the current tick.
    node_entity_ids: BTreeMap<String, EntityId>,
    monster_last_hit_cause: BTreeMap<EntityId, KillMethod>,
}

impl Stage1Session {
    pub fn new(spec: WorldSpec, seed: RunSeed) -> Self {
        let (world, mut physics, support_graph, journal) = instantiate_world(&spec, WorldId(1));
        let (bounds_min, bounds_max) = compute_world_bounds(&spec);
        let mut nav = NavGrid::new(bounds_min, bounds_max);

        for bx in &spec.static_boxes {
            if bx.collidable && bx.half_extents.y > 0.15 {
                let min = bx.center - bx.half_extents;
                let max = bx.center + bx.half_extents;
                // Upstairs, what counts is the height above that floor.
                let floor = (spec.storeys.iter())
                    .filter(|s| {
                        min.x < s.max.0 && max.x > s.min.0 && min.z < s.max.1 && max.z > s.min.1
                    })
                    .map(|s| s.height.0.min(s.height.1).max(s.floor_at(bx.center.z)))
                    .fold(0.0, f32::max);
                let inside = floor > 0.0 && spec.storeys.iter().any(|s| s.contains(bx.center));
                let floor = if inside { floor } else { 0.0 };
                if max.y > floor + 0.15 && min.y < floor + DOORWAY_M {
                    nav.add_obstacle_aabb(&bx.name, min, max, false);
                }
            }
        }

        let mut destruct_runtime = DestructionRuntime::default();
        let mut node_entity_ids = BTreeMap::new();
        for dest in &spec.destructibles {
            destruct_runtime.register_spatial(
                &dest.spec.id,
                dest.center,
                dest.half_extents,
                dest.crush_radius,
            );
            if dest.blocks_nav {
                let min = dest.center - dest.half_extents;
                let max = dest.center + dest.half_extents;
                nav.add_obstacle_aabb(&dest.spec.id, min, max, true);
            }
            if let Some((eid, _)) = world.names.iter().find(|(_, tag)| tag.0 == dest.spec.id) {
                node_entity_ids.insert(dest.spec.id.clone(), *eid);
            }
        }
        for gate in spec.siren_gates.iter().filter(|g| !g.shuts_on_siren) {
            let (min, max) = (gate.center - gate.half_extents, gate.center + gate.half_extents);
            nav.add_obstacle_aabb(&gate.name, min, max, false);
        }
        let mut doors = Vec::new();
        for door in &spec.doors {
            let entity = (world.names.iter())
                .find_map(|(&id, n)| (n.0 == door.name).then_some(id))
                .expect("every door is in the world");
            doors.push(Door::new(entity, door.open));
            if !door.open {
                let (center, half) = door.closed_box();
                nav.add_obstacle_aabb(&door.name, center - half, center + half, door.breakable);
            }
        }
        // Bake all initial tiles deterministically so frame 0 path queries are ready.
        nav.process_dirty_tiles(usize::MAX);
        physics.refresh_queries();

        let hud = HudState {
            locale: Locale::En,
            ..Default::default()
        };
        let player_spawn = spec.player_spawn;

        let mut session = Self {
            spec,
            seed,
            world,
            physics,
            nav,
            support_graph,
            destruct_runtime,
            journal,
            notebook: MonsterNotebook::default(),
            loot: LootInventory::new(),
            scent: ScentTrail::default(),
            rng: DeterministicRng::new(seed),
            camera: SpringCamera::default(),
            hud,
            outcome: GameOutcome::Playing,
            tick: 0,
            traps_triggered: 0,
            barricades_smashed: 0,
            monsters_killed: 0,
            remnants_dropped: 0,
            imprint: Imprint::default(),
            threats_paused: false,
            regen_mult: 1.0,
            footstep_mult: 1.0,
            impact_seq: 0,
            impact_power: 0.0,
            visual_events: VecDeque::new(),
            visual_event_count: 0,
            doors,
            stalker_stride: 0.0,
            footstep_timer: 0.0,
            strike_buffer: 0.0,
            safe_timer: 0.0,
            fire_exposure: 0.0,
            last_ground: player_spawn,
            bell_thrown: false,
            notebook_page: None,
            notebook_page_timer: 0.0,
            bell_windup: 0.0,
            scripted_hurt: 0.0,
            calm_mood: MusicState::Calm,
            threat_goal: None,
            threat_goal_timer: 0.0,
            pending_sounds: Vec::new(),
            node_entity_ids,
            monster_last_hit_cause: BTreeMap::new(),
        };
        let traps = session.count_traps();
        session.imprint.note(ImprintAxis::Traps, 0, traps);
        session
            .imprint
            .note(ImprintAxis::Fire, 0, session.world.oil_pools.len() as u32);
        session.update_hud(AlertState::Calm, false);
        session
    }

    /// Starts over at once. What the notebook already holds stays: dying still teaches.
    pub fn restart(&mut self) {
        let locale = self.hud.locale;
        let toast_seq = self.hud.toast_seq;
        let notebook = std::mem::take(&mut self.notebook);
        *self = Self::new(self.spec.clone(), self.seed);
        self.notebook = notebook;
        self.hud.locale = locale;
        self.hud.toast_seq = toast_seq;
        self.update_hud(AlertState::Calm, false);
    }

    /// Shows a short message. Repeating the same message shows it again.
    pub fn toast(&mut self, key: &str) {
        self.hud.last_toast_key = Some(key.into());
        self.hud.toast_seq = self.hud.toast_seq.wrapping_add(1);
    }

    pub(crate) fn impact(&mut self, power: f32) {
        self.impact_seq = self.impact_seq.wrapping_add(1);
        self.impact_power = power.clamp(0.0, 1.0);
    }

    /// Tells the camera and the effects about something that just happened.
    pub fn visual_event(&mut self, kind: VisualEventKind, position: Vec3, strength: f32) {
        const KEPT: usize = 24;
        self.visual_event_count = self.visual_event_count.wrapping_add(1);
        if self.visual_events.len() == KEPT {
            self.visual_events.pop_front();
        }
        self.visual_events.push_back(VisualEvent {
            seq: self.visual_event_count,
            kind,
            position,
            strength: strength.clamp(0.0, 1.0),
        });
    }

    /// Moves every siren gate of one kind to where it belongs after the siren.
    pub(crate) fn move_siren_gates(&mut self, shutting: bool) {
        let moving = self.spec.siren_gates.iter();
        for gate in moving.filter(|g| g.shuts_on_siren == shutting) {
            let (min, max) = (gate.center - gate.half_extents, gate.center + gate.half_extents);
            let mut place = gate.center;
            if shutting {
                self.physics
                    .add_removable_box(&gate.name, gate.center, gate.half_extents);
                self.nav.add_obstacle_aabb(&gate.name, min, max, false);
            } else {
                self.physics.remove_collider(&gate.name);
                self.nav.remove_obstacle(&gate.name);
                place += gate.open_offset;
            }
            let id = self.world.names.iter().find(|(_, n)| n.0 == gate.name);
            if let Some(tf) = id.and_then(|(id, _)| self.world.transforms.get_mut(id)) {
                tf.position = place;
            }
        }
        self.nav.process_dirty_tiles(usize::MAX);
    }

    fn count_traps(&self) -> u32 {
        let ropes = self
            .spec
            .destructibles
            .iter()
            .filter(|d| matches!(d.spec.material, uc_destruct::MaterialClass::RopeAnchor))
            .count();
        (ropes + self.world.oil_pools.len()) as u32
    }

    pub fn player_id(&self) -> EntityId {
        self.world
            .primary_player()
            .expect("Stage1Session world must have a primary player")
    }

    pub fn player_pos(&self) -> Vec3 {
        let pid = self.player_id();
        self.world.transforms[&pid].position
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = self.world.state_hash();
        h ^= self.tick.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h = h.rotate_left(13);
        h ^= (self.loot.cores_absorbed as u64)
            .wrapping_add((self.traps_triggered as u64) << 16)
            .wrapping_add((self.barricades_smashed as u64) << 32)
            .wrapping_add((self.remnants_dropped as u64) << 44);
        for part in [
            self.notebook.state_hash(),
            u64::from(self.bell_windup.to_bits()) << 32 | u64::from(self.scripted_hurt.to_bits()),
            self.scent.state_hash(),
            self.imprint.state_hash(),
            u64::from(self.footstep_timer.to_bits()) << 32
                | u64::from(self.strike_buffer.to_bits()),
            u64::from(self.safe_timer.to_bits()) << 32 | u64::from(self.fire_exposure.to_bits()),
            u64::from(self.last_ground.x.to_bits()) << 32 | u64::from(self.last_ground.z.to_bits()),
            u64::from(self.loot.core_saturation_pct.to_bits()) << 32
                | u64::from(self.loot.consecutive_misses),
            self.outcome as u64
                | u64::from(self.threats_paused) << 8
                | u64::from(self.bell_thrown) << 9,
        ] {
            h = (h ^ part).wrapping_mul(0x0100_0000_01b3).rotate_left(29);
        }
        for door in &self.doors {
            door.hash_into(|v| h = (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(29));
        }
        h
    }

    pub fn step_tick(&mut self, input: InputFrame, audio: &mut impl AudioSink) {
        if input.toggle_locale {
            self.hud.locale = match self.hud.locale {
                Locale::En => Locale::Uk,
                Locale::Uk => Locale::En,
            };
        }
        if input.restart {
            self.restart();
            return;
        }
        if self.outcome != GameOutcome::Playing {
            audio.set_music_state(
                if self.outcome == GameOutcome::Defeated {
                    MusicState::Death
                } else {
                    MusicState::Relief
                },
                99.0,
            );
            audio.update(FIXED_DT);
            return;
        }

        let pid = self.player_id();
        let mut frame_sounds = std::mem::take(&mut self.pending_sounds);
        let calm_before: Vec<EntityId> = (self.world.monsters.iter())
            .filter(|(_, m)| m.brain.reaction <= 0.0 && m.alert != AlertState::Chasing)
            .map(|(&id, _)| id)
            .collect();
        let door_at = self.player_pos();
        self.step_doors(door_at, audio);
        let prev_alive: BTreeMap<EntityId, bool> = self
            .world
            .monsters
            .iter()
            .map(|(&id, m)| (id, m.alive))
            .collect();

        // 1. Player movement & stamina.
        let prev_pos = self.world.transforms[&pid].position;
        step_player_movement(&mut self.world, &mut self.physics, pid, input, FIXED_DT);
        // Falling out of the world puts the player back on the last solid ground.
        if self.world.transforms[&pid].position.y < KILL_FLOOR_Y {
            self.world.transforms.get_mut(&pid).unwrap().position = self.last_ground;
            self.world
                .velocities
                .insert(pid, uc_ecs::Velocity::default());
        } else if self.world.velocities[&pid].0.y == 0.0 {
            self.last_ground = self.world.transforms[&pid].position;
        }
        let player_pos = self.world.transforms[&pid].position;
        let moved_dist = (player_pos - prev_pos).length();

        // Update player strike cooldown, stealth cover factor, and scent trail.
        let (player_yaw, player_pitch, crouching, sprinting, lantern_lit) = {
            let p = self.world.players.get_mut(&pid).unwrap();
            p.strike_cooldown = (p.strike_cooldown - FIXED_DT).max(0.0);
            let mut hidden: f32 = if p.crouching { 0.35 } else { 0.0 };
            for (h_id, hs) in &self.world.hiding_spots {
                if let Some(htf) = self.world.transforms.get(h_id) {
                    let dx = player_pos.x - htf.position.x;
                    let dz = player_pos.z - htf.position.z;
                    if dx * dx + dz * dz <= hs.cover_radius * hs.cover_radius {
                        let bonus = if p.crouching { 1.0 } else { 0.65 };
                        hidden = hidden.max(hs.shadow_factor * bonus);
                    }
                }
            }
            if p.lantern_lit {
                hidden *= 0.65;
            }
            p.hidden_factor = hidden.clamp(0.0, 1.0);
            (p.yaw, p.pitch, p.crouching, p.sprinting, p.lantern_lit)
        };
        self.scent.record_player_pos(player_pos, FIXED_DT);

        // Update AudioSink listener orientation.
        let fwd = Vec3::new(
            -player_yaw.sin() * player_pitch.cos(),
            player_pitch.sin(),
            -player_yaw.cos() * player_pitch.cos(),
        )
        .normalize_or_zero();
        let right = Vec3::new(player_yaw.cos(), 0.0, -player_yaw.sin());
        audio.set_listener(player_pos + Vec3::new(0.0, 1.5, 0.0), fwd, right);

        // Footstep sound impulses.
        if moved_dist > 0.015 {
            self.footstep_timer -= FIXED_DT;
            if self.footstep_timer <= 0.0 {
                let (interval, loudness) = if sprinting {
                    (0.28, 1.05)
                } else if crouching {
                    (0.62, 0.10)
                } else {
                    (0.42, 0.40)
                };
                let loudness = loudness * self.footstep_mult;
                self.footstep_timer = interval;
                frame_sounds.push(SoundEvent {
                    origin: player_pos,
                    loudness,
                });
                audio.play_3d(AudioCue::FootstepStone, player_pos, loudness * 0.55, 0.08);
            }
        }

        // 2. Bell decoy throw.
        if input.throw_bell && self.bell_windup <= 0.0 {
            if self.world.players[&pid].bells_remaining > 0 {
                self.bell_windup = BELL_WINDUP_S;
                self.visual_event(VisualEventKind::BellThrown, player_pos, 0.4);
                self.world.players.get_mut(&pid).unwrap().bells_remaining -= 1;
            } else {
                self.toast("toast.no_bells");
            }
        } else if self.bell_windup > 0.0 {
            self.bell_windup -= FIXED_DT;
            if self.bell_windup <= 0.0 {
                self.bell_windup = 0.0;
                self.bell_thrown = true;
                let spawn_p = player_pos + Vec3::new(0.0, 1.35, 0.0) + right * 0.25;
                let bell_id = self.world.spawn(Transform3D::from_translation(spawn_p));
                self.world
                    .names
                    .insert(bell_id, NameTag("bell_decoy".into()));
                self.world.bell_decoys.insert(
                    bell_id,
                    BellDecoy {
                        velocity: fwd * 10.5 + Vec3::new(0.0, 3.2, 0.0),
                        grounded: false,
                        active_timer: 4.5,
                    },
                );
                self.world.meshes.insert(
                    bell_id,
                    PrimitiveMesh::Cylinder {
                        radius: 0.12,
                        half_height: 0.14,
                    },
                );
                self.world.styles.insert(
                    bell_id,
                    SurfaceStyle {
                        base_color: [0.85, 0.55, 0.18],
                        ember_intensity: 0.9,
                        material_id: 21,
                    },
                );
            }
        }
        self.step_bell_decoys(&mut frame_sounds, audio);

        // 3. Interact (pickup remnant, cut rope trap, ignite oil pool, open exit gate).
        if input.interact {
            self.handle_interact(player_pos, &mut frame_sounds, audio);
        }

        // 4. Melee strike: answers at once, and a press slightly too early still counts.
        self.strike_buffer = if input.strike {
            STRIKE_BUFFER_S
        } else {
            (self.strike_buffer - FIXED_DT).max(0.0)
        };
        if input.strike && self.world.players[&pid].stamina < STRIKE_STAMINA {
            self.strike_buffer = 0.0;
            self.toast("toast.out_of_breath");
        }
        if self.strike_buffer > 0.0 && self.world.players[&pid].strike_cooldown <= 0.0 {
            self.strike_buffer = 0.0;
            self.player_strike(pid, player_pos, &mut frame_sounds, audio);
        }

        // 5. Destruction fire & oil pools burning.
        self.step_oil_pools(audio);
        let fire_collapses =
            self.destruct_runtime
                .step_fire(&mut self.support_graph, FIXED_DT, &mut self.journal);
        self.process_collapses(&fire_collapses, audio, &mut frame_sounds);
        self.destruct_runtime.step_debris(FIXED_DT);

        // Apply any PendingCrush impacts (e.g., hanging log crashing onto Stalker!).
        let crushes = self.destruct_runtime.drain_pending_crushes();
        for crush in crushes {
            audio.play_3d(AudioCue::LogCrash, crush.center, 1.0, 0.05);
            frame_sounds.push(SoundEvent {
                origin: crush.center,
                loudness: 2.2,
            });
            let hit_monsters: Vec<EntityId> = self
                .world
                .monsters
                .iter()
                .filter_map(|(&mid, m)| {
                    if !m.alive {
                        return None;
                    }
                    let mp = self.world.transforms[&mid].position;
                    let dx = mp.x - crush.center.x;
                    let dz = mp.z - crush.center.z;
                    if dx * dx + dz * dz <= crush.radius * crush.radius {
                        Some(mid)
                    } else {
                        None
                    }
                })
                .collect();
            if !hit_monsters.is_empty() {
                self.imprint.note(ImprintAxis::Traps, 1, 0);
                self.impact(1.0);
            }
            for mid in hit_monsters {
                let Some(m) = self.world.monsters.get_mut(&mid) else {
                    continue;
                };
                // Knowing where the core is turns a heavy blow into a finishing one.
                let known = self.notebook.knows_weakness(m.kind);
                let mult = if known { CRUSH_KNOWN_MULT } else { 1.0 };
                m.hp = (m.hp - CRUSH_DAMAGE * mult).max(0.0);
                m.stagger_timer = CRUSH_STAGGER_S;
                m.last_known_pos = Some(player_pos);
                if m.hp <= 0.0 {
                    kill_monster(m);
                    self.monster_last_hit_cause
                        .insert(mid, crush.cause.to_kill_method());
                } else {
                    self.toast("toast.trap_missed_core");
                }
            }
        }

        // 6. Notebook observation.
        let observing = input.observe && !self.threats_paused;
        let known_before = self.notebook.entries.clone();
        let observed_kind =
            self.notebook
                .step_observation(&self.world, &self.physics, pid, observing, FIXED_DT);
        if let Some(kind) = observed_kind {
            let now = &self.notebook.entries[&kind];
            let before = known_before.get(&kind).cloned().unwrap_or_default();
            self.notebook_page = Some(kind);
            self.notebook_page_timer = NOTEBOOK_PAGE_S;
            if now.weakness_unlocked && !before.weakness_unlocked {
                self.toast("toast.weakness_learned");
            } else if now.senses_unlocked && !before.senses_unlocked {
                self.toast("toast.monster_observed");
            }
        }

        // 7. Monster AI & honest senses.
        self.physics.refresh_queries();
        let ai_out = if self.threats_paused {
            uc_ai::AiStepOutput::default()
        } else {
            step_monsters(
                &mut self.world,
                &self.physics,
                &self.nav,
                &frame_sounds,
                &self.scent,
                FIXED_DT,
            )
        };
        self.keep_monsters_on_the_floor();
        for id in calm_before {
            let Some(m) = self.world.monsters.get(&id) else {
                continue;
            };
            let spotted = m.suspicion >= uc_ai::NOTICE_SPOTTED && m.brain.reaction > 0.0;
            if m.alive && !m.brain.dormant && (spotted || m.alert == AlertState::Chasing) {
                let strength = if m.kind == MonsterKind::Stalker { 1.0 } else { 0.5 };
                let at = self.world.transforms[&id].position;
                self.visual_event(VisualEventKind::MonsterNoticed, at, strength);
            }
        }
        self.feel_stalker_steps(player_pos);
        for (cue, pos) in &ai_out.sound_cues {
            audio.play_3d(*cue, *pos, 0.72, 0.08);
        }
        for (obs_id, impulse) in &ai_out.smash_requests {
            if *impulse >= uc_ai::STALKER_SMASH_IMPULSE && self.batter_door(obs_id, audio) {
                continue;
            }
            let collapses = self.destruct_runtime.try_smash(
                &mut self.support_graph,
                obs_id,
                *impulse,
                CausalSource::MonsterSmash,
                &mut self.journal,
            );
            if !collapses.is_empty() {
                self.barricades_smashed += 1;
                self.toast("toast.barricade_smashed");
                self.impact(0.6);
                let mut smash_sounds = Vec::new();
                self.process_collapses(&collapses, audio, &mut smash_sounds);
                self.pending_sounds.extend(smash_sounds);
            }
        }

        // Apply monster and fire damage, then let wounds close when nothing is hunting.
        let wounded = self.step_health(pid, player_pos, ai_out.player_damage, audio);
        let hunted = ai_out.highest_alert != AlertState::Calm;
        if wounded || hunted || self.threats_paused {
            self.safe_timer = 0.0;
        } else {
            self.safe_timer += FIXED_DT;
        }
        if self.safe_timer >= REGEN_DELAY_S {
            let p = self.world.players.get_mut(&pid).unwrap();
            let ceiling = p.max_health * REGEN_CEILING;
            if p.health < ceiling {
                p.health = (p.health + REGEN_PER_SEC * self.regen_mult * FIXED_DT).min(ceiling);
            }
        }
        if !self.threats_paused {
            let p = &self.world.players[&pid];
            let near_death = p.health < p.max_health * 0.35;
            let chased = ai_out.highest_alert == AlertState::Chasing;
            self.imprint.note_fight(chased, wounded, near_death);
            if ai_out.nearest_monster_dist <= NEAR_MONSTER_M {
                let unnoticed = matches!(ai_out.highest_alert, AlertState::Calm);
                self.imprint
                    .note(ImprintAxis::Unseen, u32::from(unnoticed), 1);
            }
        }

        // Check newly killed monsters and resolve Remnant loot drops!
        let newly_dead: Vec<EntityId> = self
            .world
            .monsters
            .iter()
            .filter_map(|(&id, m)| {
                let was_alive = prev_alive.get(&id).copied().unwrap_or(false);
                if was_alive && !m.alive {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();
        for mid in newly_dead {
            self.monsters_killed += 1;
            let fell_at = self.world.transforms[&mid].position;
            self.visual_event(VisualEventKind::Kill, fell_at, 0.8);
            self.impact(0.8);
            let (rift_power, intel, pos, burned) = {
                let m = &self.world.monsters[&mid];
                (
                    m.rift_power,
                    m.intel,
                    self.world.transforms[&mid].position,
                    m.burn_timer > 0.0,
                )
            };
            let kill_method = self.monster_last_hit_cause.remove(&mid).unwrap_or_else(|| {
                if burned {
                    KillMethod::Fire
                } else if self.world.players[&pid].hidden_factor > 0.45 {
                    KillMethod::Unseen
                } else {
                    KillMethod::Direct
                }
            });
            self.imprint
                .note_kill(kill_method, pos.distance(player_pos));
            let result = self.loot.resolve_monster_kill(
                rift_power,
                intel,
                false,
                kill_method,
                &mut self.rng,
            );
            if let Some(item) = result.remnant {
                self.remnants_dropped += 1;
                self.toast("toast.remnant_dropped");
                let rid = self
                    .world
                    .spawn(Transform3D::from_translation(Vec3::new(
                        pos.x,
                        self.spec.floor_at(pos) + 0.35,
                        pos.z,
                    )));
                self.world
                    .names
                    .insert(rid, NameTag(format!("pickup_{}", item.id)));
                self.world.remnant_pickups.insert(
                    rid,
                    RemnantPickup {
                        item_id: item.id,
                        slot: item.slot,
                        power: item.power,
                        trait_slots: item.trait_slots,
                        has_unique_trait: item.has_unique_trait,
                        affix_tag: item.affix_tag,
                        kill_method: item.kill_method,
                        collected: false,
                    },
                );
                self.world.meshes.insert(
                    rid,
                    PrimitiveMesh::Box {
                        half_extents: Vec3::new(0.22, 0.22, 0.22),
                    },
                );
                self.world.styles.insert(
                    rid,
                    SurfaceStyle {
                        base_color: [1.0, 0.42, 0.10],
                        ember_intensity: 2.2,
                        material_id: 22,
                    },
                );
            }
        }

        // 8. Adaptive music state + proximity silence ducking.
        let music_state = if self.outcome == GameOutcome::Defeated {
            MusicState::Death
        } else if self.outcome == GameOutcome::Victory {
            MusicState::Relief
        } else {
            match ai_out.highest_alert {
                AlertState::Chasing => MusicState::Chase,
                AlertState::Suspicious | AlertState::Searching | AlertState::Staggered => {
                    MusicState::Suspicion
                }
                AlertState::Calm | AlertState::Dead => self.calm_mood,
            }
        };
        let music_state = match self.calm_mood {
            held @ (MusicState::Hush | MusicState::Panic) => held,
            _ => music_state,
        };
        audio.set_music_state(music_state, ai_out.nearest_monster_dist);
        audio.update(FIXED_DT);

        // 9. Update HudState snapshot & advance clock.
        self.notebook_page_timer = (self.notebook_page_timer - FIXED_DT).max(0.0);
        self.threat_goal_timer = (self.threat_goal_timer - FIXED_DT).max(0.0);
        self.hud.lantern_lit = lantern_lit;
        self.update_hud(ai_out.highest_alert, observed_kind.is_some());

        self.tick = self.tick.saturating_add(1);
    }

    /// Monsters think in plan view; here they climb the stairs.
    fn keep_monsters_on_the_floor(&mut self) {
        if self.spec.storeys.is_empty() {
            return;
        }
        for (id, m) in &self.world.monsters {
            if m.alive
                && !m.brain.dormant
                && let Some(tf) = self.world.transforms.get_mut(id)
            {
                tf.position.y = self.spec.floor_at(tf.position);
            }
        }
    }

    /// A heavy footfall for every stride the Stalker takes near the player.
    fn feel_stalker_steps(&mut self, player_pos: Vec3) {
        const STRIDE_M: f32 = 1.5;
        const FELT_M: f32 = 26.0;
        let walking = (self.world.monsters.iter())
            .filter(|(_, m)| m.kind == MonsterKind::Stalker && m.alive && !m.brain.dormant)
            .find_map(|(id, _)| {
                let speed = self.world.velocities.get(id)?.0.length();
                Some((self.world.transforms[id].position, speed))
            });
        let Some((at, speed)) = walking else { return };
        self.stalker_stride += speed * FIXED_DT;
        if self.stalker_stride >= STRIDE_M {
            self.stalker_stride = 0.0;
            let near = 1.0 - at.distance(player_pos) / FELT_M;
            if near > 0.0 {
                self.visual_event(VisualEventKind::StalkerStep, at, near);
            }
        }
    }

    fn player_strike(
        &mut self,
        pid: EntityId,
        player_pos: Vec3,
        sounds: &mut Vec<SoundEvent>,
        audio: &mut impl AudioSink,
    ) {
        {
            let p = self.world.players.get_mut(&pid).unwrap();
            p.stamina -= STRIKE_STAMINA;
            p.strike_cooldown = STRIKE_COOLDOWN_S;
        }
        audio.play_3d(AudioCue::PlayerStrike, player_pos, 0.75, 0.08);
        self.visual_event(VisualEventKind::StrikeSwing, player_pos, 0.4);
        let hit = strike_monster(&mut self.world, pid, STRIKE_RANGE_M, &self.notebook);
        // A clean ambush is quiet. A brawl is not.
        let loudness = match (hit.target, hit.from_behind) {
            (_, true) => 0.35,
            (Some(_), false) => 0.95,
            (None, _) => 0.5,
        };
        sounds.push(SoundEvent {
            origin: player_pos,
            loudness,
        });
        let Some(target) = hit.target else {
            return;
        };
        self.imprint.note_strike(self.tick);
        self.impact(if hit.from_behind || hit.killed {
            0.9
        } else {
            0.45
        });
        let hit_pos = self.world.transforms[&target].position;
        audio.play_3d(AudioCue::PlayerHit, hit_pos, 0.8, 0.08);
        let felt = if hit.from_behind || hit.killed { 0.9 } else { 0.55 };
        self.visual_event(VisualEventKind::StrikeHit, hit_pos, felt);
        if hit.killed {
            let method = if hit.from_behind {
                KillMethod::Unseen
            } else {
                KillMethod::Direct
            };
            self.monster_last_hit_cause.insert(target, method);
        } else if hit.from_behind {
            self.toast("toast.ambush");
        } else if !hit.staggered {
            self.toast("toast.shrugged_off");
        }
    }

    /// Applies this tick's damage. Returns whether the player was wounded.
    fn step_health(
        &mut self,
        pid: EntityId,
        player_pos: Vec3,
        monster_damage: f32,
        audio: &mut impl AudioSink,
    ) -> bool {
        let monster_damage = monster_damage + std::mem::take(&mut self.scripted_hurt);
        if self.threats_paused {
            return false;
        }
        let in_fire = self.world.oil_pools.iter().any(|(oid, pool)| {
            pool.ignited
                && flat_distance(self.world.transforms[oid].position, player_pos) <= pool.radius
        });
        let mut damage = monster_damage;
        if in_fire {
            let before = self.fire_exposure;
            self.fire_exposure += FIXED_DT;
            if self.fire_exposure > FIRE_GRACE_S {
                damage += FIRE_DAMAGE_PER_SEC * FIXED_DT;
                if (before * 2.0).floor() != (self.fire_exposure * 2.0).floor() {
                    audio.play_3d(AudioCue::PlayerHit, player_pos, 0.5, 0.05);
                    self.toast("toast.burning");
                }
            }
        } else {
            self.fire_exposure = 0.0;
        }
        if damage <= 0.0 {
            return false;
        }
        if monster_damage > 0.0 {
            audio.play_3d(AudioCue::PlayerHit, player_pos, 0.9, 0.05);
            self.impact(0.75);
            // Whoever stands closest just swung.
            let from = (self.world.monsters.iter())
                .filter(|(_, m)| m.alive && !m.brain.dormant)
                .map(|(id, _)| self.world.transforms[id].position)
                .min_by(|a, b| a.distance(player_pos).total_cmp(&b.distance(player_pos)))
                .unwrap_or(player_pos);
            let strength = 0.4 + monster_damage / 60.0;
            self.visual_event(VisualEventKind::PlayerHurt { from }, player_pos, strength);
        }
        let p = self.world.players.get_mut(&pid).unwrap();
        p.health = (p.health - damage).max(0.0);
        if p.health <= 0.0 {
            self.outcome = GameOutcome::Defeated;
        }
        true
    }

    fn update_hud(&mut self, highest_alert: AlertState, observing: bool) {
        let pid = self.player_id();
        let player_pos = self.player_pos();
        let p = &self.world.players[&pid];
        self.hud.stamina_ratio = (p.stamina / p.max_stamina.max(1.0)).clamp(0.0, 1.0);
        self.hud.health_ratio = (p.health / p.max_health.max(1.0)).clamp(0.0, 1.0);
        self.hud.hidden_factor = p.hidden_factor;
        self.hud.bells_remaining = p.bells_remaining;
        self.hud.alert_state = highest_alert;
        self.hud.observed_kinds = self.notebook.unlocked_count();
        self.hud.cores_absorbed = self.loot.cores_absorbed;
        self.hud.remnants_collected = self.loot.total_collected() as u32;
        self.hud.outcome = self.outcome;

        // The page of whatever was studied last, for a few seconds after looking away.
        self.hud.observe_progress = 0.0;
        self.hud.notebook_title_key = None;
        self.hud.notebook_line_keys.clear();
        if let Some(kind) = self.notebook_page
            && self.notebook_page_timer > 0.0
            && let Some(entry) = self.notebook.entries.get(&kind)
        {
            if observing && !entry.weakness_unlocked {
                self.hud.observe_progress = entry.observed_progress;
            }
            let id = match kind {
                MonsterKind::Drone => "drone",
                MonsterKind::Stalker => "stalker",
            };
            self.hud.notebook_title_key = Some(format!("notebook.{id}.name"));
            for (known, part) in [
                (entry.senses_unlocked, "senses"),
                (entry.habits_unlocked, "habits"),
                (entry.weakness_unlocked, "weakness"),
            ] {
                if known {
                    self.hud
                        .notebook_line_keys
                        .push(format!("notebook.{id}.{part}"));
                }
            }
        }

        // Being hunted replaces the current goal, and lingers a moment so it can be read.
        let threat = match highest_alert {
            AlertState::Chasing => Some("goal.break_sight"),
            AlertState::Searching => Some("goal.stay_hidden"),
            _ => None,
        };
        if threat.is_some() && (self.threat_goal_timer <= 0.0 || threat != Some("goal.stay_hidden"))
        {
            self.threat_goal = threat;
            self.threat_goal_timer = THREAT_GOAL_HOLD_S;
        } else if self.threat_goal_timer <= 0.0 {
            self.threat_goal = None;
        }
        let goal = if self.outcome != GameOutcome::Playing {
            None
        } else {
            Some(
                self.threat_goal
                    .unwrap_or_else(|| self.proving_ground_goal(player_pos)),
            )
        };
        self.hud.objective_key = goal.map(Into::into);
        self.hud.context_prompt_key = self.nearest_context_prompt(player_pos);
    }

    /// The hunted goal currently on screen, if any (`goal.break_sight` / `goal.stay_hidden`).
    pub fn threat_goal(&self) -> Option<&'static str> {
        self.threat_goal
    }

    fn living(&self, kind: MonsterKind) -> bool {
        self.world
            .monsters
            .values()
            .any(|m| m.alive && !m.brain.dormant && m.kind == kind)
    }

    fn rope_intact(&self) -> bool {
        self.spec.destructibles.iter().any(|d| {
            matches!(d.spec.material, uc_destruct::MaterialClass::RopeAnchor)
                && !self.support_graph.is_broken(&d.spec.id)
        })
    }

    /// Teaches observe, bell, oil and rope in that order. Read from the world as it is, so
    /// skipping or wasting a step never leaves a goal that cannot be done.
    fn proving_ground_goal(&self, player_pos: Vec3) -> &'static str {
        if self.world.remnant_pickups.iter().any(|(rid, r)| {
            !r.collected && flat_distance(self.world.transforms[rid].position, player_pos) < 14.0
        }) {
            return "goal.take_remnant";
        }
        let in_yard = player_pos.z > -1.0;
        if in_yard && self.living(MonsterKind::Drone) {
            let pool_unlit = self
                .world
                .oil_pools
                .values()
                .any(|p| !p.ignited && p.burn_remaining <= 0.0 && !p.spent());
            let bells = self.world.players[&self.player_id()].bells_remaining;
            return if !self.notebook.knows_weakness(MonsterKind::Drone) {
                "goal.observe_drone"
            } else if self.world.oil_pools.values().any(|p| p.ignited) {
                "goal.let_it_burn"
            } else if !pool_unlit {
                "goal.drone_no_oil"
            } else if !self.bell_thrown && bells > 0 {
                "goal.throw_bell"
            } else {
                "goal.light_oil"
            };
        }
        if in_yard {
            return "goal.go_gauntlet";
        }
        if self.living(MonsterKind::Stalker) && player_pos.z > -17.5 {
            return if !self.rope_intact() {
                "goal.slip_past"
            } else if !self.notebook.knows_weakness(MonsterKind::Stalker) {
                "goal.observe_stalker"
            } else {
                "goal.cut_rope"
            };
        }
        "goal.open_gate"
    }

    fn step_bell_decoys(&mut self, frame_sounds: &mut Vec<SoundEvent>, audio: &mut impl AudioSink) {
        let mut to_despawn = Vec::new();
        let bell_ids: Vec<EntityId> = self.world.bell_decoys.keys().copied().collect();
        for bid in bell_ids {
            let Some(mut bell) = self.world.bell_decoys.get(&bid).copied() else {
                continue;
            };
            let Some(mut tf) = self.world.transforms.get(&bid).copied() else {
                continue;
            };
            bell.active_timer -= FIXED_DT;
            if !bell.grounded {
                bell.velocity.y -= 18.0 * FIXED_DT;
                let step = bell.velocity * FIXED_DT;
                let ahead = self.physics.raycast(
                    tf.position,
                    step.normalize_or_zero(),
                    step.length() + 0.12,
                );
                if let Some(hit) = ahead
                    && hit.normal.y < 0.7
                {
                    // Bounces off walls instead of flying through them.
                    let into = bell.velocity.dot(hit.normal).min(0.0);
                    bell.velocity = (bell.velocity - hit.normal * (into * 1.35)) * 0.6;
                } else {
                    tf.position += step;
                }
                let floor = self.spec.floor_at(tf.position) + 0.14;
                if tf.position.y <= floor {
                    tf.position.y = floor;
                    bell.velocity = Vec3::ZERO;
                    bell.grounded = true;
                    audio.play_3d(AudioCue::BellRing, tf.position, 0.95, 0.04);
                    frame_sounds.push(SoundEvent {
                        origin: tf.position,
                        loudness: 2.6,
                    });
                }
            }
            if bell.active_timer <= 0.0 {
                to_despawn.push(bid);
            } else {
                self.world.bell_decoys.insert(bid, bell);
                self.world.transforms.insert(bid, tf);
            }
        }
        for bid in to_despawn {
            self.world.despawn(bid);
        }
    }

    fn step_oil_pools(&mut self, audio: &mut impl AudioSink) {
        let pool_ids: Vec<EntityId> = self.world.oil_pools.keys().copied().collect();
        for oid in pool_ids {
            let Some(mut pool) = self.world.oil_pools.get(&oid).copied() else {
                continue;
            };
            if pool.ignited {
                pool.burn_remaining = (pool.burn_remaining - FIXED_DT).max(0.0);
                if pool.burn_remaining <= 0.0 {
                    pool.ignited = false;
                    pool.burn_remaining = uc_ecs::OilPool::SPENT;
                    if let Some(style) = self.world.styles.get_mut(&oid) {
                        style.ember_intensity = 0.0;
                        style.base_color = [0.05, 0.05, 0.06];
                    }
                    let light_tag = oil_light_tag(oid);
                    let light = self
                        .world
                        .names
                        .iter()
                        .find_map(|(&id, n)| (n.0 == light_tag).then_some(id));
                    if let Some(id) = light {
                        self.world.despawn(id);
                    }
                } else if self.tick.is_multiple_of(45) {
                    let pos = self.world.transforms[&oid].position;
                    audio.play_3d(AudioCue::FireCrackle, pos, 0.45, 0.1);
                }
                self.world.oil_pools.insert(oid, pool);
            }
        }
    }

    /// Sets a pool of oil on fire.
    pub(crate) fn light_pool(&mut self, oid: EntityId, audio: &mut impl AudioSink) {
        let pos = self.world.transforms[&oid].position;
        let radius = self.world.oil_pools[&oid].radius;
        if let Some(pool) = self.world.oil_pools.get_mut(&oid) {
            pool.ignited = true;
            pool.burn_remaining = OIL_BURN_S;
        }
        if let Some(style) = self.world.styles.get_mut(&oid) {
            style.ember_intensity = 2.0;
            style.base_color = [1.0, 0.36, 0.05];
        }
        let lid = self.world.spawn(Transform3D::from_translation(
            pos + Vec3::new(0.0, 1.2, 0.0),
        ));
        self.world.names.insert(lid, NameTag(oil_light_tag(oid)));
        self.world.lights.insert(
            lid,
            PointLight {
                color: [1.0, 0.36, 0.04],
                intensity: 2.8,
                radius: 8.5,
            },
        );
        self.destruct_runtime
            .ignite_near(&self.support_graph, pos, radius + 1.4);
        self.traps_triggered += 1;
        self.imprint.note(ImprintAxis::Fire, 1, 0);
        let caught = self.world.monsters.iter().any(|(mid, m)| {
            m.alive
                && !m.brain.dormant
                && flat_distance(self.world.transforms[mid].position, pos) <= radius
        });
        if caught {
            self.imprint.note(ImprintAxis::Traps, 1, 0);
        }
        self.impact(0.5);
        audio.play_3d(AudioCue::OilIgnite, pos, 1.0, 0.05);
        self.pending_sounds.push(SoundEvent {
            origin: pos,
            loudness: 1.9,
        });
        self.toast("toast.oil_ignited");
        self.visual_event(VisualEventKind::Ignite, pos, 1.0);
    }

    fn handle_interact(
        &mut self,
        player_pos: Vec3,
        frame_sounds: &mut Vec<SoundEvent>,
        audio: &mut impl AudioSink,
    ) {
        // 1. Collect nearby Remnant pickup.
        let nearby_pickup = self.world.remnant_pickups.iter().find_map(|(&rid, r)| {
            if r.collected {
                return None;
            }
            let pos = self.world.transforms[&rid].position;
            let dist = (pos - player_pos).length();
            if dist <= PICKUP_REACH_M {
                Some(rid)
            } else {
                None
            }
        });
        if let Some(rid) = nearby_pickup {
            let pickup = self.world.remnant_pickups.get_mut(&rid).unwrap();
            pickup.collected = true;
            let pos = self.world.transforms[&rid].position;
            let item = uc_loot::RemnantItem {
                id: pickup.item_id.clone(),
                name_key: format!(
                    "remnant.slot.{}",
                    format!("{:?}", pickup.slot).to_lowercase()
                ),
                slot: pickup.slot,
                power: pickup.power,
                trait_slots: pickup.trait_slots,
                has_unique_trait: pickup.has_unique_trait,
                affix_tag: pickup.affix_tag.clone(),
                kill_method: pickup.kill_method,
            };
            self.loot.equip(item);
            self.world.despawn(rid);
            audio.play_3d(AudioCue::RemnantStitch, pos, 0.85, 0.04);
            self.toast("toast.remnant_found");
            self.visual_event(VisualEventKind::PickUp, pos, 0.4);
            return;
        }

        if let Some(i) = self.door_in_reach(player_pos) {
            self.use_door(i, audio);
            return;
        }

        // 2. Cut unbroken rope anchor.
        let rope_id = self
            .spec
            .destructibles
            .iter()
            .find(|d| {
                !self.support_graph.is_broken(&d.spec.id)
                    && matches!(d.spec.material, uc_destruct::MaterialClass::RopeAnchor)
                    && {
                        let dx = d.center.x - player_pos.x;
                        let dz = d.center.z - player_pos.z;
                        dx * dx + dz * dz <= ROPE_REACH_M * ROPE_REACH_M
                    }
            })
            .map(|d| d.spec.id.clone());
        if let Some(id) = rope_id {
            let pos = self.destruct_runtime.node_center(&id).unwrap_or(player_pos);
            let collapses = self.destruct_runtime.sever_and_record(
                &mut self.support_graph,
                &id,
                CausalSource::PlayerTrap,
                &mut self.journal,
            );
            if !collapses.is_empty() {
                self.traps_triggered += 1;
                audio.play_3d(AudioCue::RopeSnap, pos, 0.9, 0.06);
                self.toast("toast.rope_cut");
                self.process_collapses(&collapses, audio, frame_sounds);
            }
            return;
        }

        // 3. Ignite unignited oil pool.
        let pool_target = self.world.oil_pools.iter().find_map(|(&oid, pool)| {
            if pool.ignited || pool.spent() {
                return None;
            }
            let pos = self.world.transforms[&oid].position;
            let dx = pos.x - player_pos.x;
            let dz = pos.z - player_pos.z;
            let reach = pool.radius + POOL_REACH_BEYOND_EDGE_M;
            if dx * dx + dz * dz <= reach * reach {
                Some(oid)
            } else {
                None
            }
        });
        if let Some(oid) = pool_target {
            self.light_pool(oid, audio);
            return;
        }

        // 4. Open extraction gate.
        let gate_target = self.world.extraction_gates.iter().find_map(|(&gid, g)| {
            if g.open {
                return None;
            }
            let pos = self.world.transforms[&gid].position;
            let dx = pos.x - player_pos.x;
            let dz = pos.z - player_pos.z;
            let reach = g.radius + 1.0;
            if dx * dx + dz * dz <= reach * reach {
                Some((gid, pos))
            } else {
                None
            }
        });
        if let Some((gid, pos)) = gate_target {
            self.world.extraction_gates.get_mut(&gid).unwrap().open = true;
            if let Some(tf) = self.world.transforms.get_mut(&gid) {
                tf.position.y += 3.8;
            }
            audio.play_3d(AudioCue::GateOpen, pos, 1.0, 0.02);
            self.outcome = GameOutcome::Victory;
        }
    }

    fn process_collapses(
        &mut self,
        collapses: &[uc_destruct::CollapseEvent],
        audio: &mut impl AudioSink,
        sounds: &mut Vec<SoundEvent>,
    ) {
        let mut nav_dirty = false;
        for ev in collapses {
            self.physics.remove_collider(&ev.node_id);
            if self.nav.remove_obstacle(&ev.node_id) {
                nav_dirty = true;
            }
            if let Some(eid) = self.node_entity_ids.remove(&ev.node_id) {
                let pos = self
                    .world
                    .transforms
                    .get(&eid)
                    .map(|t| t.position)
                    .unwrap_or(Vec3::ZERO);
                audio.play_3d(AudioCue::CrateSmash, pos, 0.9, 0.08);
                sounds.push(SoundEvent {
                    origin: pos,
                    loudness: 1.8,
                });
                self.world.despawn(eid);
            }
        }
        if nav_dirty {
            self.nav.process_dirty_tiles(16);
        }
        self.physics.refresh_queries();
    }

    fn nearest_context_prompt(&self, player_pos: Vec3) -> Option<String> {
        let near = |id: &EntityId, reach: f32| {
            flat_distance(self.world.transforms[id].position, player_pos) <= reach
        };
        let live = || {
            self.world
                .monsters
                .iter()
                .filter(|(_, m)| m.alive && !m.brain.dormant)
        };
        let player = &self.world.players[&self.player_id()];

        // Staying alive comes first.
        let sniffing = live().any(|(id, m)| {
            matches!(m.alert, AlertState::Searching | AlertState::Suspicious) && near(id, 7.0)
        });
        if sniffing && player.hidden_factor >= 0.5 {
            return Some("prompt.hold_still".into());
        }
        if live().any(|(id, m)| {
            near(id, STRIKE_RANGE_M)
                && is_unaware_from_behind(m, self.world.transforms[id].position, player_pos)
        }) {
            return Some("prompt.ambush".into());
        }

        let usable = if self
            .world
            .remnant_pickups
            .iter()
            .any(|(id, r)| !r.collected && near(id, PICKUP_REACH_M))
        {
            Some("prompt.collect_remnant")
        } else if self.door_in_reach(player_pos).is_some() {
            Some("prompt.open_door")
        } else if self.spec.destructibles.iter().any(|d| {
            !self.support_graph.is_broken(&d.spec.id)
                && matches!(d.spec.material, uc_destruct::MaterialClass::RopeAnchor)
                && flat_distance(d.center, player_pos) <= ROPE_REACH_M
        }) {
            Some("prompt.cut_rope")
        } else if self.world.oil_pools.iter().any(|(id, pool)| {
            !pool.ignited && !pool.spent() && near(id, pool.radius + POOL_REACH_BEYOND_EDGE_M)
        }) {
            Some("prompt.ignite_oil")
        } else if self
            .world
            .extraction_gates
            .iter()
            .any(|(id, g)| !g.open && near(id, g.radius + 1.0))
        {
            Some("prompt.open_gate")
        } else if live().any(|(id, m)| near(id, 16.0) && !self.notebook.knows_weakness(m.kind)) {
            Some("prompt.observe")
        } else {
            None
        };
        usable.map(Into::into)
    }
}

fn oil_light_tag(pool: EntityId) -> String {
    format!("oil_fire_light_{}", pool.index)
}

pub(crate) fn flat_distance(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.z - b.z)
}

fn compute_world_bounds(spec: &WorldSpec) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(-30.0);
    let mut max = Vec3::splat(30.0);
    if let Some(first) = spec.zones.first() {
        min = first.bounds_min;
        max = first.bounds_max;
        for z in &spec.zones[1..] {
            min = min.min(z.bounds_min);
            max = max.max(z.bounds_max);
        }
    }
    (min, max)
}

/// Deterministic autonomous Stage 1 proving-ground bot that executes the core loop:
/// sneak & observe -> lure Drone with bell -> ignite oil trap -> collect dropped Remnant
/// -> trigger Stalker cover smash -> cut rope log trap -> open extraction gate.
pub fn run_stage1_bot(spec: &WorldSpec, seed: RunSeed, max_ticks: u64) -> BotReport {
    let mut session = Stage1Session::new(spec.clone(), seed);
    let mut audio = uc_audio::HeadlessAudioSink::new();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase {
        StudyDrone,
        BurnDrone,
        SneakToRope,
        DropLog,
        GoToGate,
    }

    let mut phase = Phase::StudyDrone;
    let mut timer = 0u64;
    let mut bell_wait = 0u64;

    for _ in 0..max_ticks {
        if session.outcome != GameOutcome::Playing {
            break;
        }
        timer += 1;
        bell_wait = bell_wait.saturating_sub(1);
        let pos = session.player_pos();
        let pid = session.player_id();
        let me = session.world.players[&pid].clone();
        let find = |kind: MonsterKind| {
            session
                .world
                .monsters
                .iter()
                .find(|(_, m)| m.alive && m.kind == kind)
                .map(|(id, m)| (session.world.transforms[id].position, m.clone()))
        };
        let drone = find(MonsterKind::Drone);
        let stalker = find(MonsterKind::Stalker);
        let chaser = [&drone, &stalker]
            .into_iter()
            .flatten()
            .find(|(_, m)| m.alert == AlertState::Chasing)
            .cloned();
        let pickup =
            session.world.remnant_pickups.iter().find_map(|(rid, r)| {
                (!r.collected).then(|| session.world.transforms[rid].position)
            });

        let mut input = InputFrame::default();
        let mut target = pos;
        // Where to look while standing still, and where a bell should land.
        let mut look: Option<Vec3> = None;
        let mut throw_at: Option<Vec3> = None;
        if me.lantern_lit {
            input.toggle_lantern = true;
        }

        if let Some(rp) = pickup {
            target = rp;
            input.interact = flat_distance(pos, rp) <= 2.4;
        } else {
            match phase {
                Phase::StudyDrone => {
                    // In the arch, crouched, watching the loop.
                    target = Vec3::new(1.4, 0.0, 11.6);
                    input.crouch = true;
                    input.observe = true;
                    look = drone.as_ref().map(|(p, _)| *p);
                    if session.notebook.knows_weakness(MonsterKind::Drone)
                        || drone.is_none()
                        || timer > 900
                    {
                        phase = Phase::BurnDrone;
                        timer = 0;
                    }
                }
                Phase::BurnDrone => {
                    let pool = session
                        .world
                        .oil_pools
                        .iter()
                        .map(|(id, p)| (session.world.transforms[id].position, *p))
                        .next();
                    match (&drone, pool) {
                        (Some((drone_pos, _)), Some((pool_pos, pool))) if !pool.spent() => {
                            // Just inside reach of the oil, with the arch behind.
                            target = pool_pos + Vec3::new(-0.2, 0.0, 3.75);
                            input.crouch = true;
                            look = Some(pool_pos);
                            let in_reach = flat_distance(pos, pool_pos) <= pool.radius + 1.5;
                            if !pool.ignited {
                                input.interact = in_reach
                                    && flat_distance(*drone_pos, pool_pos) < pool.radius - 0.4;
                                if in_reach && bell_wait == 0 && me.bells_remaining > 2 {
                                    throw_at = Some(pool_pos);
                                }
                            }
                        }
                        (Some((drone_pos, _)), _) => {
                            // Wasted the oil: fight it.
                            target = *drone_pos;
                            look = Some(*drone_pos);
                        }
                        _ => {
                            phase = Phase::SneakToRope;
                            timer = 0;
                        }
                    }
                }
                Phase::SneakToRope => {
                    target = Vec3::new(4.2, 0.0, -5.6);
                    input.crouch = pos.z < 0.5;
                    if flat_distance(pos, target) < 0.8 || timer > 700 {
                        phase = Phase::DropLog;
                        timer = 0;
                    }
                }
                Phase::DropLog => {
                    target = Vec3::new(4.2, 0.0, -5.6);
                    input.crouch = true;
                    input.observe = true;
                    let log = Vec3::new(0.0, 0.0, -9.5);
                    match &stalker {
                        Some((s_pos, _)) if session.rope_intact() => {
                            look = Some(*s_pos);
                            let known = session.notebook.knows_weakness(MonsterKind::Stalker);
                            input.interact =
                                (known || timer > 900) && flat_distance(*s_pos, log) < 1.9;
                            if known && bell_wait == 0 && me.bells_remaining > 0 {
                                look = Some(log);
                                throw_at = Some(log);
                            }
                        }
                        _ => {
                            phase = Phase::GoToGate;
                            timer = 0;
                        }
                    }
                }
                Phase::GoToGate => {
                    if let Some(gate) = &spec.extraction_gate {
                        target = gate.position + Vec3::new(0.0, 0.0, 1.2);
                        input.interact = flat_distance(pos, gate.position) <= gate.radius + 0.8;
                    }
                }
            }
        }

        // A fair fight when there is no other way: back out of a swing, answer after it.
        let mut retreat = false;
        if let Some((m_pos, m)) = &chaser {
            let dist = flat_distance(pos, *m_pos);
            if dist < 3.5 && phase != Phase::GoToGate {
                look = Some(*m_pos);
                retreat = m.brain.attack_windup > 0.0;
                if !retreat {
                    target = pos;
                    input.interact = false;
                    input.strike = dist <= 2.0 && me.strike_cooldown <= 0.0;
                }
                input.crouch = false;
            }
        }

        // Route via NavGrid waypoints so bot navigates walls cleanly.
        let steer = session
            .nav
            .find_path(pos, target, NavAgentProfile::Human)
            .and_then(|pts| pts.into_iter().find(|p| flat_distance(*p, pos) > 0.6))
            .unwrap_or(target);
        let moving = flat_distance(pos, target) > 0.35;
        let face = if moving { Some(steer) } else { look };
        if let Some(at) = if retreat { look } else { face } {
            let to_t = at - pos;
            let mut dyaw = (-to_t.x).atan2(-to_t.z) - me.yaw;
            while dyaw > std::f32::consts::PI {
                dyaw -= std::f32::consts::TAU;
            }
            while dyaw < -std::f32::consts::PI {
                dyaw += std::f32::consts::TAU;
            }
            input.look_delta[0] = dyaw.clamp(-0.25, 0.25);
            if retreat {
                input.move_axis = [0.0, -1.0];
            } else if moving {
                input.move_axis = [0.0, 1.0];
            }
            if let Some(spot) = throw_at
                && !moving
                && look == Some(spot)
                && dyaw.abs() < 0.05
            {
                input.throw_bell = true;
                bell_wait = 330;
            }
        }
        input.sprint = moving
            && !input.crouch
            && me.stamina > 35.0
            && (chaser.is_some() || phase == Phase::GoToGate);

        session.step_tick(input, &mut audio);
    }

    let final_pos = session.player_pos();
    BotReport {
        world: spec.name.clone(),
        seed: seed.0,
        victory: session.outcome == GameOutcome::Victory,
        defeated: session.outcome == GameOutcome::Defeated,
        ticks: session.tick,
        final_hash: format!("{:016x}", session.state_hash()),
        monsters_observed: session.notebook.unlocked_count(),
        traps_triggered: session.traps_triggered,
        barricades_smashed: session.barricades_smashed,
        monsters_killed: session.monsters_killed,
        remnants_dropped: session.remnants_dropped,
        remnants_collected: session.loot.total_collected() as u32,
        cores_absorbed: session.loot.cores_absorbed,
        final_health: session.world.players[&session.player_id()].health,
        imprint: session.imprint.readings(),
        final_player_pos: [final_pos.x, final_pos.y, final_pos.z],
    }
}
