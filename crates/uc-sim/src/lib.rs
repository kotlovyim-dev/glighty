//! Integrated UniqueCore Stage 1 simulation session (`Stage1Session`) and
//! deterministic autonomous proving-ground bot (`run_stage1_bot`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uc_ai::{
    MonsterNotebook, ScentTrail, SoundEvent, player_melee_strike, step_monsters,
};
use uc_audio::AudioSink;
use uc_core::{
    AlertState, AudioCue, DeterministicRng, EntityId, FIXED_DT, GameOutcome, KillMethod, Locale,
    MusicState, RunSeed, Vec3, WorldId,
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
    footstep_timer: f32,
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
                if max.y > 0.15 && min.y < 2.2 {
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
            if let Some((eid, _)) = world
                .names
                .iter()
                .find(|(_, tag)| tag.0 == dest.spec.id)
            {
                node_entity_ids.insert(dest.spec.id.clone(), *eid);
            }
        }
        // Bake all initial tiles deterministically so frame 0 path queries are ready.
        nav.process_dirty_tiles(usize::MAX);
        physics.refresh_queries();

        let hud = HudState {
            locale: Locale::En,
            ..Default::default()
        };

        Self {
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
            footstep_timer: 0.0,
            pending_sounds: Vec::new(),
            node_entity_ids,
            monster_last_hit_cause: BTreeMap::new(),
        }
    }

    pub fn restart(&mut self) {
        let locale = self.hud.locale;
        *self = Self::new(self.spec.clone(), self.seed);
        self.hud.locale = locale;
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

        // 1. Player movement & stamina.
        let prev_pos = self.world.transforms[&pid].position;
        step_player_movement(&mut self.world, &mut self.physics, pid, input, FIXED_DT);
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
                    (0.62, 0.16)
                } else {
                    (0.42, 0.45)
                };
                self.footstep_timer = interval;
                frame_sounds.push(SoundEvent {
                    origin: player_pos,
                    loudness,
                });
                audio.play_3d(AudioCue::FootstepStone, player_pos, loudness * 0.55, 0.08);
            }
        }

        // 2. Bell decoy throw.
        if input.throw_bell {
            let can_throw = self.world.players[&pid].bells_remaining > 0;
            if can_throw {
                self.world.players.get_mut(&pid).unwrap().bells_remaining -= 1;
                let spawn_p = player_pos + Vec3::new(0.0, 1.35, 0.0) + right * 0.25;
                let bell_id = self.world.spawn(Transform3D::from_translation(spawn_p));
                self.world.names.insert(bell_id, NameTag("bell_decoy".into()));
                self.world.bell_decoys.insert(
                    bell_id,
                    BellDecoy {
                        velocity: fwd * 9.5 + Vec3::new(0.0, 3.2, 0.0),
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

        // 4. Melee strike (kills Drone, only staggers Stalker).
        if input.strike {
            let (stamina, cd) = {
                let p = &self.world.players[&pid];
                (p.stamina, p.strike_cooldown)
            };
            if stamina >= 18.0 && cd <= 0.0 {
                {
                    let p = self.world.players.get_mut(&pid).unwrap();
                    p.stamina -= 18.0;
                    p.strike_cooldown = 0.65;
                }
                audio.play_3d(AudioCue::PlayerStrike, player_pos, 0.75, 0.08);
                frame_sounds.push(SoundEvent {
                    origin: player_pos,
                    loudness: 0.95,
                });
                let (_hit, target, killed) = player_melee_strike(&mut self.world, pid, 2.2);
                if killed && let Some(tid) = target {
                    self.monster_last_hit_cause.insert(tid, KillMethod::Direct);
                }
            }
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
            for mid in hit_monsters {
                if let Some(m) = self.world.monsters.get_mut(&mid) {
                    m.hp = (m.hp - 320.0).max(0.0);
                    m.stagger_timer = 1.6;
                    self.monster_last_hit_cause
                        .insert(mid, crush.cause.to_kill_method());
                    if m.hp <= 0.0 {
                        m.alive = false;
                        m.alert = AlertState::Dead;
                        hide_monster_visuals(&mut self.world, mid);
                    }
                }
            }
        }

        // 6. Notebook observation.
        if let Some(kind) = self.notebook.step_observation(
            &self.world,
            &self.physics,
            pid,
            input.observe,
            FIXED_DT,
        ) && self
            .notebook
            .entries
            .get(&kind)
            .is_some_and(|e| e.weakness_unlocked)
        {
            self.hud.last_toast_key = Some("toast.monster_observed".into());
        }

        // 7. Monster AI & honest senses.
        self.physics.refresh_queries();
        let prev_alive: BTreeMap<EntityId, bool> = self
            .world
            .monsters
            .iter()
            .map(|(&id, m)| (id, m.alive))
            .collect();
        let ai_out = step_monsters(
            &mut self.world,
            &self.physics,
            &self.nav,
            &frame_sounds,
            &self.scent,
            FIXED_DT,
        );
        for (cue, pos) in ai_out.sound_cues {
            audio.play_3d(cue, pos, 0.72, 0.08);
        }
        for (obs_id, impulse) in ai_out.smash_requests {
            let collapses = self.destruct_runtime.try_smash(
                &mut self.support_graph,
                &obs_id,
                impulse,
                CausalSource::MonsterSmash,
                &mut self.journal,
            );
            if !collapses.is_empty() {
                self.barricades_smashed += 1;
                self.hud.last_toast_key = Some("toast.barricade_smashed".into());
                let mut smash_sounds = Vec::new();
                self.process_collapses(&collapses, audio, &mut smash_sounds);
                self.pending_sounds.extend(smash_sounds);
            }
        }

        // Apply monster damage to player.
        if ai_out.player_damage > 0.0 {
            let p = self.world.players.get_mut(&pid).unwrap();
            p.health = (p.health - ai_out.player_damage).max(0.0);
            audio.play_3d(AudioCue::PlayerHit, player_pos, 0.9, 0.05);
            if p.health <= 0.0 {
                self.outcome = GameOutcome::Defeated;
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
            let (rift_power, intel, pos, burned) = {
                let m = &self.world.monsters[&mid];
                (
                    m.rift_power,
                    m.intel,
                    self.world.transforms[&mid].position,
                    m.burn_timer > 0.0,
                )
            };
            let kill_method = self
                .monster_last_hit_cause
                .remove(&mid)
                .unwrap_or_else(|| {
                    if burned {
                        KillMethod::Fire
                    } else if self.world.players[&pid].hidden_factor > 0.45 {
                        KillMethod::Unseen
                    } else {
                        KillMethod::Direct
                    }
                });
            let result = self.loot.resolve_monster_kill(
                rift_power,
                intel,
                false,
                kill_method,
                &mut self.rng,
            );
            if let Some(item) = result.remnant {
                self.remnants_dropped += 1;
                self.hud.last_toast_key = Some("toast.remnant_found".into());
                let rid = self
                    .world
                    .spawn(Transform3D::from_translation(Vec3::new(pos.x, 0.35, pos.z)));
                self.world
                    .names
                    .insert(rid, NameTag(format!("pickup_{}", item.id)));
                self.world.remnant_pickups.insert(
                    rid,
                    RemnantPickup {
                        item_id: item.id,
                        slot: item.slot,
                        power: item.power,
                        affix_tag: item.affix_tag,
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
                AlertState::Calm | AlertState::Dead => MusicState::Calm,
            }
        };
        audio.set_music_state(music_state, ai_out.nearest_monster_dist);
        audio.update(FIXED_DT);

        // 9. Update HudState snapshot & advance clock.
        let p = &self.world.players[&pid];
        self.hud.stamina_ratio = (p.stamina / p.max_stamina.max(1.0)).clamp(0.0, 1.0);
        self.hud.health_ratio = (p.health / p.max_health.max(1.0)).clamp(0.0, 1.0);
        self.hud.hidden_factor = p.hidden_factor;
        self.hud.lantern_lit = lantern_lit;
        self.hud.bells_remaining = p.bells_remaining;
        self.hud.alert_state = ai_out.highest_alert;
        self.hud.observe_progress = self.notebook.max_progress();
        self.hud.observed_kinds = self.notebook.unlocked_count();
        self.hud.cores_absorbed = self.loot.cores_absorbed;
        self.hud.remnants_collected = self.loot.total_collected() as u32;
        self.hud.outcome = self.outcome;
        self.hud.context_prompt_key = self.nearest_context_prompt(player_pos);

        self.tick = self.tick.saturating_add(1);
    }

    fn step_bell_decoys(
        &mut self,
        frame_sounds: &mut Vec<SoundEvent>,
        audio: &mut impl AudioSink,
    ) {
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
                tf.position += bell.velocity * FIXED_DT;
                if tf.position.y <= 0.14 {
                    tf.position.y = 0.14;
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
                    if let Some(style) = self.world.styles.get_mut(&oid) {
                        style.ember_intensity = 0.0;
                        style.base_color = [0.05, 0.05, 0.06];
                    }
                } else if self.tick.is_multiple_of(45) {
                    let pos = self.world.transforms[&oid].position;
                    audio.play_3d(AudioCue::FireCrackle, pos, 0.45, 0.1);
                }
                self.world.oil_pools.insert(oid, pool);
            }
        }
    }

    fn handle_interact(
        &mut self,
        player_pos: Vec3,
        frame_sounds: &mut Vec<SoundEvent>,
        audio: &mut impl AudioSink,
    ) {
        // 1. Collect nearby Remnant pickup.
        let nearby_pickup = self
            .world
            .remnant_pickups
            .iter()
            .find_map(|(&rid, r)| {
                if r.collected {
                    return None;
                }
                let pos = self.world.transforms[&rid].position;
                let dist = (pos - player_pos).length();
                if dist <= 2.8 { Some(rid) } else { None }
            });
        if let Some(rid) = nearby_pickup {
            let pickup = self.world.remnant_pickups.get_mut(&rid).unwrap();
            pickup.collected = true;
            let pos = self.world.transforms[&rid].position;
            let item = uc_loot::RemnantItem {
                id: pickup.item_id.clone(),
                name_key: format!("remnant.slot.{}", format!("{:?}", pickup.slot).to_lowercase()),
                slot: pickup.slot,
                power: pickup.power,
                trait_slots: 0,
                has_unique_trait: false,
                affix_tag: pickup.affix_tag.clone(),
                kill_method: KillMethod::Fire,
            };
            self.loot.equip(item);
            self.world.despawn(rid);
            audio.play_3d(AudioCue::RemnantStitch, pos, 0.85, 0.04);
            self.hud.last_toast_key = Some("toast.remnant_found".into());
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
                        dx * dx + dz * dz <= 3.6 * 3.6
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
                self.hud.last_toast_key = Some("toast.rope_cut".into());
                self.process_collapses(&collapses, audio, frame_sounds);
            }
            return;
        }

        // 3. Ignite unignited oil pool.
        let pool_target = self.world.oil_pools.iter().find_map(|(&oid, pool)| {
            if pool.ignited {
                return None;
            }
            let pos = self.world.transforms[&oid].position;
            let dx = pos.x - player_pos.x;
            let dz = pos.z - player_pos.z;
            let reach = pool.radius + 1.6;
            if dx * dx + dz * dz <= reach * reach {
                Some((oid, pos, pool.radius))
            } else {
                None
            }
        });
        if let Some((oid, pos, radius)) = pool_target {
            if let Some(pool) = self.world.oil_pools.get_mut(&oid) {
                pool.ignited = true;
                pool.burn_remaining = 10.0;
            }
            if let Some(style) = self.world.styles.get_mut(&oid) {
                style.ember_intensity = 2.0;
                style.base_color = [1.0, 0.36, 0.05];
            }
            let lid = self
                .world
                .spawn(Transform3D::from_translation(pos + Vec3::new(0.0, 1.2, 0.0)));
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
            audio.play_3d(AudioCue::OilIgnite, pos, 1.0, 0.05);
            frame_sounds.push(SoundEvent {
                origin: pos,
                loudness: 1.9,
            });
            self.hud.last_toast_key = Some("toast.oil_ignited".into());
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
        for (&rid, r) in &self.world.remnant_pickups {
            if !r.collected && (self.world.transforms[&rid].position - player_pos).length() <= 2.8 {
                return Some("prompt.collect_remnant".into());
            }
        }
        for d in &self.spec.destructibles {
            if !self.support_graph.is_broken(&d.spec.id)
                && matches!(d.spec.material, uc_destruct::MaterialClass::RopeAnchor)
                && (Vec3::new(d.center.x, 0.0, d.center.z) - Vec3::new(player_pos.x, 0.0, player_pos.z)).length() <= 3.6
            {
                return Some("prompt.cut_rope".into());
            }
        }
        for (&oid, pool) in &self.world.oil_pools {
            if !pool.ignited
                && (self.world.transforms[&oid].position - player_pos).length() <= pool.radius + 1.6
            {
                return Some("prompt.ignite_oil".into());
            }
        }
        for (&gid, g) in &self.world.extraction_gates {
            if !g.open {
                let pos = self.world.transforms[&gid].position;
                let dx = pos.x - player_pos.x;
                let dz = pos.z - player_pos.z;
                if (dx * dx + dz * dz).sqrt() <= g.radius + 1.0 {
                    return Some("prompt.open_gate".into());
                }
            }
        }
        None
    }
}

fn hide_monster_visuals(world: &mut World, monster_id: EntityId) {
    if let Some(tf) = world.transforms.get_mut(&monster_id) {
        tf.position.y = -20.0;
    }
    if let Some(name) = world.names.get(&monster_id).cloned() {
        let core_name = format!("{}_core", name.0);
        let core_id = world
            .names
            .iter()
            .find_map(|(&id, tag)| if tag.0 == core_name { Some(id) } else { None });
        if let Some(cid) = core_id
            && let Some(tf) = world.transforms.get_mut(&cid)
        {
            tf.position.y = -20.0;
        }
    }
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
        ObserveCartYard,
        IgniteOilTrap,
        WaitOilKill,
        CollectRemnants,
        ApproachBarricade,
        CutRopeTrap,
        GoToGate,
    }

    let mut phase = Phase::ObserveCartYard;
    let mut timer = 0u64;
    let mut threw_bell = false;

    for _ in 0..max_ticks {
        if session.outcome != GameOutcome::Playing {
            break;
        }
        timer += 1;
        let pos = session.player_pos();
        let pid = session.player_id();
        let yaw = session.world.players[&pid].yaw;

        let mut input = InputFrame::default();
        let mut target = pos;

        match phase {
            Phase::ObserveCartYard => {
                target = Vec3::new(0.0, 0.0, 8.2);
                input.crouch = true;
                input.observe = true;
                if (pos - target).length() < 1.2 || timer > 260 {
                    if !threw_bell {
                        input.throw_bell = true;
                        threw_bell = true;
                    }
                    phase = Phase::IgniteOilTrap;
                    timer = 0;
                }
            }
            Phase::IgniteOilTrap => {
                target = Vec3::new(1.5, 0.0, 6.2);
                input.observe = true;
                if (pos.x - 1.5).hypot(pos.z - 4.5) <= 3.6 {
                    input.interact = true;
                    phase = Phase::WaitOilKill;
                    timer = 0;
                }
            }
            Phase::WaitOilKill => {
                target = Vec3::new(-1.5, 0.0, 5.2);
                input.crouch = true;
                input.observe = true;
                let drone_alive = session
                    .world
                    .monsters
                    .values()
                    .any(|m| m.kind == uc_core::MonsterKind::Drone && m.alive);
                if !drone_alive || timer > 240 {
                    phase = Phase::CollectRemnants;
                    timer = 0;
                }
            }
            Phase::CollectRemnants => {
                let next_pickup = session
                    .world
                    .remnant_pickups
                    .iter()
                    .find_map(|(&rid, r)| {
                        if !r.collected {
                            Some(session.world.transforms[&rid].position)
                        } else {
                            None
                        }
                    });
                if let Some(rp) = next_pickup {
                    target = Vec3::new(rp.x, 0.0, rp.z);
                    if (pos.x - rp.x).hypot(pos.z - rp.z) <= 2.4 {
                        input.interact = true;
                    }
                } else {
                    phase = Phase::ApproachBarricade;
                    timer = 0;
                }
            }
            Phase::ApproachBarricade => {
                target = Vec3::new(2.8, 0.0, -5.8);
                input.observe = true;
                // Make sure player steers around `wood_barricade_01` if still intact.
                if pos.z > -3.0 {
                    target = Vec3::new(3.4, 0.0, -2.5);
                }
                if (pos.x - 2.4).hypot(pos.z - -7.8) <= 3.3 || timer > 320 {
                    phase = Phase::CutRopeTrap;
                    timer = 0;
                }
            }
            Phase::CutRopeTrap => {
                target = Vec3::new(2.4, 0.0, -7.8);
                if (pos.x - 2.4).hypot(pos.z - -7.8) <= 3.2 {
                    input.interact = true;
                }
                if session.support_graph.is_broken("rope_anchor_01") || timer > 180 {
                    phase = Phase::GoToGate;
                    timer = 0;
                }
            }
            Phase::GoToGate => {
                // Pick up any dropped remnant along the way before exiting.
                let next_pickup = session
                    .world
                    .remnant_pickups
                    .iter()
                    .find_map(|(&rid, r)| {
                        if !r.collected {
                            Some(session.world.transforms[&rid].position)
                        } else {
                            None
                        }
                    });
                if let Some(rp) = next_pickup {
                    target = Vec3::new(rp.x, 0.0, rp.z);
                    if (pos.x - rp.x).hypot(pos.z - rp.z) <= 2.4 {
                        input.interact = true;
                    }
                } else if let Some(gate) = &spec.extraction_gate {
                    target = Vec3::new(gate.position.x, 0.0, gate.position.z + 1.2);
                    if (pos.x - gate.position.x).hypot(pos.z - gate.position.z) <= gate.radius + 0.8
                    {
                        input.interact = true;
                    }
                }
            }
        }

        // Route via NavGrid waypoints so bot navigates walls cleanly.
        let steer = session
            .nav
            .find_path(pos, target, NavAgentProfile::Human)
            .and_then(|pts| pts.into_iter().find(|p| (p.x - pos.x).hypot(p.z - pos.z) > 0.6))
            .unwrap_or(target);
        let to_t = Vec3::new(steer.x - pos.x, 0.0, steer.z - pos.z);
        if to_t.length() > 0.25 {
            let desired_yaw = (-to_t.x).atan2(-to_t.z);
            let mut dyaw = desired_yaw - yaw;
            while dyaw > std::f32::consts::PI {
                dyaw -= std::f32::consts::TAU;
            }
            while dyaw < -std::f32::consts::PI {
                dyaw += std::f32::consts::TAU;
            }
            input.look_delta[0] = dyaw.clamp(-0.25, 0.25);
            input.move_axis = [0.0, 1.0];
            input.sprint = phase == Phase::GoToGate && session.world.players[&pid].stamina > 35.0;
        }
        // If blocked by a Drone in melee range, strike it.
        let drone_close = session.world.monsters.iter().any(|(&mid, m)| {
            m.alive
                && m.kind == uc_core::MonsterKind::Drone
                && (session.world.transforms[&mid].position - pos).length() <= 1.8
        });
        if drone_close {
            input.strike = true;
        }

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
        final_player_pos: [final_pos.x, final_pos.y, final_pos.z],
    }
}
