//! Integrated Stage 2 Edgewall Prologue simulation session (`PrologueSession`)
//! and deterministic autonomous prologue bot (`run_prologue_bot`).

mod guide;
mod guided_bot;

pub use guided_bot::{GuidedReport, Pace, run_guided_bot, run_guided_bot_from, run_guided_bot_watched};

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uc_ai::{MonsterNotebook, kill_monster, send_dormant, wake_monster};
use uc_anim::{GameFeelOutput, GameFeelState};
use uc_audio::AudioSink;
use uc_core::{
    AccessibilityConfig, AlertState, AudioCue, EntityId, FIXED_DT, GameOutcome, HeroBackground,
    Locale, MonsterKind, MusicState, PlaystyleAxis, PrologueBeat, RiftCategory, RunSeed, Vec3,
    WorldId,
};
use uc_destruct::DestructionJournal;
use uc_ecs::{InputFrame, World};
use uc_narrative::{
    DialogueBundle, DialogueEffect, PrologueDirector, available_options, choose_option,
};
use uc_nav::NavAgentProfile;
use uc_realm::{RealmInstance, RealmKind, RealmRegistry, RealmState, SoulBridge};
use uc_world::WorldSpec;

use crate::life::{Life, SHELTER_Y};
use guide::Guide;
use crate::{ImprintAxis, ImprintReading, Stage1Session, flat_distance};

const TALK_REACH_M: f32 = 3.2;
/// Siren first, then the tear, then something climbs out of it.
const TEAR_AT_S: f32 = 2.0;
const DRONE_AT_S: f32 = 3.6;
/// The Stalker comes out at least this far from the player where the level allows it.
const STALKER_DISTANCE_M: f32 = 12.0;
/// Time the Stalker stands and roars before it runs.
const STALKER_ROAR_S: f32 = 0.9;
/// It runs faster than the player walks and slower than the player sprints.
const CHASE_HASTE: f32 = 1.12;
/// In the wide city the Stalker keeps the player's scent: this often it knows where they are,
/// unless they are hiding.
const HUNT_EVERY_S: f32 = 1.2;
const HIDDEN_ENOUGH: f32 = 0.5;
const THREAD_LATEST_S: f32 = 3.5;
const UNPICK_S: f32 = 2.0;
const ENDING_S: f32 = 3.4;

/// The camera of a cinematic moment, for the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CinematicShot {
    pub eye: Vec3,
    pub target: Vec3,
    pub fov_y_deg: f32,
    /// Changes when the picture cuts, so nothing is blended across the cut.
    pub shot: u32,
}

/// Structured telemetry report emitted by [`run_prologue_bot`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PrologueBotReport {
    pub world: String,
    pub background: String,
    pub seed: u64,
    pub victory: bool,
    pub defeated: bool,
    pub ticks: u64,
    pub final_hash: String,
    pub final_beat: String,
    pub abyss_snapshot_taken: bool,
    pub projected_to_trial: bool,
    pub contagion_intensity: f32,
    pub npcs_talked: u32,
    pub facts_count: usize,
    pub traps_triggered: u32,
    pub attempts: u32,
    /// How this run was played, on the ten Imprint axes.
    pub imprint: Vec<ImprintReading>,
    pub final_player_pos: [f32; 3],
}

/// Complete Stage 2 Edgewall Prologue session composing Stage 1 mechanics,
/// `PrologueDirector`, branching dialogue, `RealmRegistry`, and `GameFeelState`.
pub struct PrologueSession {
    pub base: Stage1Session,
    pub director: PrologueDirector,
    pub dialogue: DialogueBundle,
    pub registry: RealmRegistry,
    pub reality_id: WorldId,
    pub abyss_id: Option<WorldId>,
    pub trial_id: Option<WorldId>,
    pub game_feel: GameFeelState,
    pub last_feel: GameFeelOutput,
    pub accessibility: AccessibilityConfig,
    pub active_dialogue: Option<(String, String)>,
    pub active_npc: Option<EntityId>,
    pub active_speaker_key: Option<String>,
    pub active_text_key: Option<String>,
    pub active_option_keys: Vec<String>,
    radio_timer: f32,
    heartbeat_timer: f32,
    rift_sound_played: bool,
    /// Seconds since the current beat's event began (siren, or arrival at the Tailors).
    beat_clock: f32,
    drone_out: bool,
    calm_clock: f32,
    siren_sounded: bool,
    gates_shut: bool,
    hunt_clock: f32,
    /// The guided steps of `WorldSpec::story`, where the level has them.
    guide: Guide,
    /// The page held up to read, as its place in `WorldSpec::inspectables`.
    reading: Option<usize>,
    /// Which power lines of the level have current.
    pub power: BTreeMap<String, bool>,
    /// People who live their day, and run when the Rift opens.
    life: Life,
    tailors_met: bool,
    stalker_settled: bool,
    /// Pinned monsters being taken apart, with the time left.
    unpicking: Vec<(EntityId, f32)>,
    dread_stage: u8,
    ending: Option<f32>,
    checkpoint: Option<Checkpoint>,
    /// Button presses made during a hit-stop. They act on the next live tick.
    held_input: InputFrame,
}

/// Where a lost chase resumes.
#[derive(Clone, Debug)]
struct Checkpoint {
    director: PrologueDirector,
    talked: BTreeSet<String>,
    drone_dead: bool,
    bells: u32,
    notebook: MonsterNotebook,
    place: Vec3,
}

impl PrologueSession {
    pub fn new(
        spec: WorldSpec,
        dialogue: DialogueBundle,
        background: HeroBackground,
        seed: RunSeed,
    ) -> Self {
        let mut base = Stage1Session::new(spec.clone(), seed);
        // The Rift is still closed: nothing that lives in it is here yet.
        let monster_ids: Vec<EntityId> = base.world.monsters.keys().copied().collect();
        for id in monster_ids {
            send_dormant(&mut base.world, id);
        }
        match background {
            HeroBackground::Medic => base.regen_mult = 2.0,
            HeroBackground::Courier => base.footstep_mult = 0.75,
            HeroBackground::Scavenger => {}
        }
        let director = PrologueDirector::new(seed, background);

        // Start Rift portals dormant in OrdinaryDay; they tear open at Beat 2 (RiftOpens).
        let rift_names: Vec<String> = base
            .world
            .rift_portals
            .keys()
            .filter_map(|id| base.world.names.get(id).map(|n| n.0.clone()))
            .collect();
        for rift in base.world.rift_portals.values_mut() {
            rift.active = false;
            rift.sealed = false;
            rift.escalation_timer = 0.0;
        }
        for name in &rift_names {
            let light_name = format!("{name}_light");
            if let Some((&lid, _)) = base.world.names.iter().find(|(_, n)| n.0 == light_name)
                && let Some(light) = base.world.lights.get_mut(&lid)
            {
                light.intensity = 0.0;
            }
        }
        for (&eid, portal) in &base.world.rift_portals {
            if !portal.active
                && let Some(style) = base.world.styles.get_mut(&eid)
            {
                style.ember_intensity = 0.0;
            }
        }

        // Keep the Abyss threshold gate dim until QuarantineContagion completes.
        for &gid in base.world.extraction_gates.keys() {
            if let Some(style) = base.world.styles.get_mut(&gid) {
                style.ember_intensity = 0.15;
            }
        }

        // Apply HeroBackground starting perks.
        let pid = base.player_id();
        if let Some(player) = base.world.players.get_mut(&pid) {
            match background {
                HeroBackground::Scavenger => player.bells_remaining = 5,
                HeroBackground::Medic => {
                    player.max_health = 120.0;
                    player.health = 120.0;
                }
                HeroBackground::Courier => {
                    player.max_stamina = 120.0;
                    player.stamina = 120.0;
                }
            }
        }

        let life = Life::new(&spec, &mut base.world);
        for (id, name) in &base.world.names {
            let Some(npc) = spec.npcs.iter().find(|n| n.name == name.0) else {
                continue;
            };
            // A person without a model of their own borrows one, so nobody is a grey block.
            if let Some(asset) = base.world.mesh_assets.get_mut(id)
                && uc_anim::character_rig(&asset.0).is_none()
            {
                asset.0 = npc.role.default_mesh_asset().into();
            }
        }

        let mut registry = RealmRegistry::new();
        let reality_id = registry.register(RealmInstance {
            state: RealmState::Active,
            kind: RealmKind::Reality,
            spec_name: spec.name.clone(),
            world: base.world.clone(),
            journal: base.journal.clone(),
        });

        let mut session = Self {
            base,
            director,
            dialogue,
            registry,
            reality_id,
            abyss_id: None,
            trial_id: None,
            game_feel: GameFeelState::default(),
            last_feel: GameFeelOutput::default(),
            accessibility: AccessibilityConfig::default(),
            active_dialogue: None,
            active_npc: None,
            active_speaker_key: None,
            active_text_key: None,
            active_option_keys: Vec::new(),
            radio_timer: 1.2,
            heartbeat_timer: 0.6,
            rift_sound_played: false,
            beat_clock: 0.0,
            drone_out: false,
            calm_clock: 0.0,
            siren_sounded: false,
            gates_shut: false,
            hunt_clock: 0.0,
            life,
            guide: Guide::default(),
            reading: None,
            power: BTreeMap::new(),
            tailors_met: false,
            stalker_settled: false,
            unpicking: Vec::new(),
            dread_stage: 0,
            ending: None,
            checkpoint: None,
            held_input: InputFrame::default(),
        };
        session.start_guide();
        session.sync_hud();
        let first = std::mem::take(&mut session.base.spec.start_step);
        if first > 0 {
            session.jump_to_step(first);
        }
        session
    }

    /// After losing the chase: back to the mouth of the alley, with everything said and learned.
    /// At any other time: the prologue from the beginning.
    pub fn restart(&mut self) {
        let resume = if self.base.outcome == GameOutcome::Defeated {
            self.checkpoint.clone()
        } else {
            None
        };
        let retry = (self.base.outcome == GameOutcome::Defeated)
            .then(|| self.take_retry())
            .flatten();
        let locale = self.base.hud.locale;
        let toast_seq = self.base.hud.toast_seq;
        let access = self.accessibility;
        let bg = self.director.background;
        *self = Self::new(
            self.base.spec.clone(),
            self.dialogue.clone(),
            bg,
            self.base.seed,
        );
        self.base.hud.locale = locale;
        self.base.hud.toast_seq = toast_seq;
        self.accessibility = access;
        if let Some(retry) = retry {
            self.apply_retry(retry);
        } else if let Some(point) = resume {
            self.resume_from(point);
        }
        self.sync_hud();
    }

    fn resume_from(&mut self, point: Checkpoint) {
        let pid = self.player_id();
        self.base.world.transforms.get_mut(&pid).unwrap().position = point.place;
        self.base.last_ground = point.place;
        let player = self.base.world.players.get_mut(&pid).unwrap();
        player.bells_remaining = point.bells.max(1);
        player.yaw = 0.0;
        for (id, npc) in &mut self.base.world.npcs {
            npc.talked = point
                .talked
                .contains(self.base.world.names.get(id).map_or("", |n| n.0.as_str()));
        }
        self.base.notebook = point.notebook.clone();
        self.director = point.director.clone();
        self.show_rift(1.0);
        self.rift_sound_played = true;
        self.drone_out = true;
        self.beat_clock = DRONE_AT_S;
        self.siren_sounded = true;
        self.gates_shut = true;
        self.base.move_siren_gates(false);
        self.base.move_siren_gates(true);
        self.life.evacuate(&mut self.base.world);
        self.wake_roamers();
        let resume_at = self.marker("drone_resume");
        if !point.drone_dead
            && let Some(id) = self.monster(MonsterKind::Drone)
        {
            // Far side of the square, looking away: time to breathe before trying again.
            wake_monster(&mut self.base.world, id, resume_at, std::f32::consts::PI);
            self.base
                .world
                .monsters
                .get_mut(&id)
                .unwrap()
                .brain
                .patrol_wait = 4.0;
        }
        self.checkpoint = Some(point);
    }

    /// Monsters that have no part in the story and only make the streets dangerous.
    fn wake_roamers(&mut self) {
        let story = [
            self.monster(MonsterKind::Drone),
            self.monster(MonsterKind::Stalker),
        ];
        for spec in &self.base.spec.monsters {
            let named = self.base.world.monsters.keys().copied().find(|id| {
                let name = self.base.world.names.get(id);
                name.is_some_and(|n| n.0 == spec.name) && !story.contains(&Some(*id))
            });
            // The café opening brings its own monsters out when their moment comes.
            let named = named.filter(|_| {
                !(["pack_", "tiny_", "dragged_"].iter()).any(|p| spec.name.starts_with(p))
            });
            if let Some(id) = named {
                wake_monster(&mut self.base.world, id, spec.position, 0.0);
            }
        }
    }

    /// The named story point nearest to the player.
    fn marker(&self, id: &str) -> Vec3 {
        let pos = self.player_pos();
        self.base
            .spec
            .nearest_marker(id, pos, 0.0)
            .unwrap_or_else(|| self.rift_anchor())
    }

    fn player_in(&self, area: &str) -> bool {
        self.base.spec.in_area(area, self.player_pos())
    }

    /// Whether the level has a Wall and the player is on the wrong side of it.
    fn outside(&self) -> bool {
        self.base.spec.areas.iter().any(|a| a.id == "inside_wall") && !self.player_in("inside_wall")
    }

    /// The first monster of a kind belongs to the story; levels list it first.
    fn monster(&self, kind: MonsterKind) -> Option<EntityId> {
        self.base
            .world
            .monsters
            .iter()
            .find_map(|(&id, m)| (m.kind == kind).then_some(id))
    }

    pub fn player_id(&self) -> EntityId {
        self.base.player_id()
    }

    pub fn player_pos(&self) -> Vec3 {
        self.base.player_pos()
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = self.base.state_hash();
        h ^= self.director.state_hash().rotate_left(7);
        if let Some(id) = self.abyss_id {
            h ^= (id.0 as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        if let Some(id) = self.trial_id {
            h ^= (id.0 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        if let Some((tree, node)) = &self.active_dialogue {
            for b in tree.as_bytes().iter().chain(node.as_bytes().iter()) {
                h ^= *b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        let mut mix = |v: u64| h = (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(19);
        mix(u64::from(self.beat_clock.to_bits()));
        mix(u64::from(self.ending.map_or(u32::MAX, f32::to_bits)));
        mix(u64::from(self.calm_clock.to_bits()));
        mix(u64::from(self.hunt_clock.to_bits()));
        self.life.hash_into(&mut mix);
        self.guide.hash_into(&mut mix);
        for on in self.power.values() {
            mix(u64::from(*on));
        }
        mix(self.reading.map_or(0, |i| i as u64 + 1));
        mix(u64::from(self.siren_sounded) << 1 | u64::from(self.gates_shut));
        mix(u64::from(self.rift_sound_played)
            | u64::from(self.drone_out) << 1
            | u64::from(self.tailors_met) << 2
            | u64::from(self.stalker_settled) << 3
            | u64::from(self.dread_stage) << 8);
        for (id, left) in &self.unpicking {
            mix(u64::from(id.index) << 32 | u64::from(left.to_bits()));
        }
        if let Some(point) = &self.checkpoint {
            mix(point.director.state_hash());
            mix(point.notebook.state_hash());
            mix(u64::from(point.place.x.to_bits()) << 32 | u64::from(point.place.z.to_bits()));
            mix(u64::from(point.bells) << 8
                | u64::from(point.drone_dead) << 7
                | point.talked.len() as u64);
        }
        h
    }

    pub fn active_flaws(&self) -> &BTreeSet<String> {
        &self.director.active_flaws
    }

    /// Syncs current ECS & DestructionJournal state into the hosted Reality realm.
    pub fn sync_reality_realm(&mut self) {
        if let Some(inst) = self.registry.get_mut(self.reality_id) {
            inst.world = self.base.world.clone();
            inst.journal = self.base.journal.clone();
        }
    }

    /// Snapshots Edgewall (including destruction scars) into a new Abyss echo realm.
    pub fn force_abyss_snapshot(&mut self) -> Option<WorldId> {
        if let Some(existing) = self.abyss_id {
            return Some(existing);
        }
        self.sync_reality_realm();
        let (category, anchor) = self
            .base
            .world
            .rift_portals
            .iter()
            .next()
            .map(|(&id, rift)| (rift.category, self.base.world.transforms[&id].position))
            .unwrap_or((RiftCategory::Wound, Vec3::ZERO));
        let abyss_id = self
            .registry
            .snapshot_to_abyss(self.reality_id, "edgewall_abyss_echo", category, anchor)
            .ok()?;
        self.abyss_id = Some(abyss_id);
        self.director.abyss_snapshot_taken = true;
        Some(abyss_id)
    }

    /// Projects player consciousness from Edgewall into the Kar-Velen Trial preserving `SoulBridge`.
    pub fn project_to_kar_velen(
        &mut self,
        audio: &mut impl AudioSink,
    ) -> Result<WorldId, uc_realm::RealmError> {
        if let Some(existing) = self.trial_id {
            return Ok(existing);
        }
        // Whatever was broken on the way is part of the Edgewall that gets remembered.
        self.force_abyss_snapshot();
        self.sync_reality_realm();
        let bridge = SoulBridge {
            facts: self.director.facts.to_string_map(),
            death_cracks: 0,
            cores_absorbed: self.base.loot.cores_absorbed,
            profile: self.director.profile.clone(),
            active_skills: Vec::new(),
        };
        let trial_instance = RealmInstance {
            state: RealmState::Active,
            kind: RealmKind::Trial,
            spec_name: "kar_velen".into(),
            world: World::new(WorldId(99)),
            journal: DestructionJournal::new(),
        };
        let tid =
            self.registry
                .project_to_trial(self.reality_id, trial_instance, "kar_velen", bridge)?;
        self.trial_id = Some(tid);
        self.director.projected_to_trial = true;
        self.director.advance_to(PrologueBeat::AbyssThreshold);
        for (&gid, gate) in &mut self.base.world.extraction_gates {
            gate.open = true;
            if let Some(tf) = self.base.world.transforms.get_mut(&gid) {
                tf.position.y += 3.8;
            }
        }
        self.base.outcome = GameOutcome::Victory;
        audio.play_3d(AudioCue::RiftTearOpen, self.player_pos(), 1.0, 0.0);
        self.base.toast("toast.projected_abyss");
        self.close_dialogue();
        self.sync_hud();
        Ok(tid)
    }

    fn open_dialogue(&mut self, npc_id: EntityId, tree_id: String, audio: &mut impl AudioSink) {
        let Some(tree) = self.dialogue.trees.get(&tree_id) else {
            return;
        };
        // Said it all already, or the siren is going and there is no time for the long version.
        let hurried = tree_id == "watchman_intro" && self.director.rift_active;
        let talked = self.base.world.npcs.get(&npc_id).is_some_and(|n| n.talked);
        let entry = match &tree.repeat_node {
            _ if self.siren_sounded && tree.nodes.contains_key("siren") => "siren".into(),
            Some(again) if talked || hurried => again.clone(),
            _ => tree.entry_node.clone(),
        };
        // Stop on the spot instead of gliding past the speaker.
        let pid = self.player_id();
        if let Some(vel) = self.base.world.velocities.get_mut(&pid) {
            vel.0 = Vec3::new(0.0, vel.0.y, 0.0);
        }
        self.active_npc = Some(npc_id);
        self.active_dialogue = Some((tree_id, entry));
        self.refresh_dialogue_cache();
        audio.play_3d(AudioCue::DialogueClick, self.player_pos(), 0.7, 0.0);
    }

    fn close_dialogue(&mut self) {
        self.active_dialogue = None;
        self.active_npc = None;
        self.active_speaker_key = None;
        self.active_text_key = None;
        self.active_option_keys.clear();
    }

    fn refresh_dialogue_cache(&mut self) {
        let Some((tree_id, node_id)) = &self.active_dialogue else {
            self.active_speaker_key = None;
            self.active_text_key = None;
            self.active_option_keys.clear();
            return;
        };
        if let Some(node) = self
            .dialogue
            .trees
            .get(tree_id)
            .and_then(|t| t.nodes.get(node_id))
        {
            self.active_speaker_key = Some(node.speaker_key.clone());
            self.active_text_key = Some(node.text_key.clone());
            self.active_option_keys = available_options(
                node,
                &self.director.facts,
                self.director.background,
                &self.director.active_flaws,
            )
            .into_iter()
            .map(|o| o.label_key.clone())
            .collect();
        } else {
            self.close_dialogue();
        }
    }

    fn handle_dialogue_choice(&mut self, choice_one_based: u8, audio: &mut impl AudioSink) {
        let Some((tree_id, node_id)) = self.active_dialogue.clone() else {
            return;
        };
        let Some(node) = self
            .dialogue
            .trees
            .get(&tree_id)
            .and_then(|t| t.nodes.get(&node_id))
            .cloned()
        else {
            self.close_dialogue();
            return;
        };
        let idx = (choice_one_based as usize).saturating_sub(1);
        let Ok((next_node, effects)) = choose_option(
            &node,
            &self.director.facts,
            self.director.background,
            &self.director.active_flaws,
            idx,
        ) else {
            return;
        };
        audio.play_3d(AudioCue::DialogueClick, self.player_pos(), 0.75, 0.02);
        self.note_choice(&node, &effects);
        self.director.apply_effects(&effects);
        match next_node {
            Some(next_id) => {
                self.active_dialogue = Some((tree_id, next_id));
                self.refresh_dialogue_cache();
            }
            None => {
                if let Some(nid) = self.active_npc
                    && let Some(npc) = self.base.world.npcs.get_mut(&nid)
                {
                    npc.talked = true;
                    if let Some(name) = self.base.world.names.get(&nid) {
                        let met = format!("met_{}", name.0);
                        self.director.facts.set_bool(&met, true);
                        if name.0 == "stuck_boy" && !self.director.facts.has_flag("helped_boy") {
                            self.base.toast("toast.boy_wants_dog");
                        }
                    }
                }
                self.close_dialogue();
            }
        }
    }

    /// Records what was picked on the Imprint, but only when the scene offered that choice.
    fn note_choice(&mut self, node: &uc_narrative::DialogueNode, picked: &[DialogueEffect]) {
        let has = |effects: &[DialogueEffect], wanted: &[PlaystyleAxis]| {
            effects.iter().any(
                |e| matches!(e, DialogueEffect::RecordPlaystyle { axis, .. } if wanted.contains(axis)),
            )
        };
        let offered: Vec<Vec<DialogueEffect>> = available_options(
            node,
            &self.director.facts,
            self.director.background,
            &self.director.active_flaws,
        )
        .into_iter()
        .map(|o| o.effects.clone())
        .collect();
        for (axis, wanted) in [
            (ImprintAxis::Word, &[PlaystyleAxis::Deception][..]),
            (ImprintAxis::Protection, &[PlaystyleAxis::Protection][..]),
            (ImprintAxis::Risk, &[PlaystyleAxis::Sacrifice][..]),
        ] {
            if offered.iter().any(|e| has(e, wanted)) {
                // Risk is counted in ticks, so a deliberate sacrifice weighs as two seconds of it.
                let weight = if axis == ImprintAxis::Risk { 120 } else { 1 };
                let taken = if has(picked, wanted) { weight } else { 0 };
                self.base.imprint.note(axis, taken, weight);
            }
        }
    }

    fn sound_siren(&mut self, audio: &mut impl AudioSink) {
        let at = self.rift_anchor() + Vec3::new(-8.0, 4.0, 2.0);
        audio.play_3d(AudioCue::SirenAlarm, at, 0.9, 0.0);
        self.base.toast("toast.siren_wail");
        self.siren_sounded = true;
        self.base.move_siren_gates(false);
        let rift = self.rift_anchor();
        self.life.sound_alarm(&self.base.world, rift);
    }

    /// After the siren: the city gates fall once the player is inside.
    fn step_siren(&mut self) {
        if !self.siren_sounded {
            return;
        }
        if !self.gates_shut && !self.outside() {
            self.gates_shut = true;
            self.base.move_siren_gates(true);
        }
    }

    /// Names each district the first time the player walks into it on a calm day.
    fn name_district(&mut self) {
        let pos = self.player_pos();
        let zones = &self.base.spec.zones;
        let here = zones.iter().find(|z| z.contains_point(pos + Vec3::Y));
        if let Some(id) = here.map(|z| z.id.0.clone()) {
            let fact = format!("been_{id}");
            if !self.director.facts.has_flag(&fact) {
                self.director.facts.set_bool(&fact, true);
                self.base.toast(&format!("district.{id}"));
            }
        }
    }

    /// The camera to use instead of the follow camera while a cinematic moment plays.
    pub fn cinematic_shot(&self) -> Option<CinematicShot> {
        self.scene_camera()
    }

    /// Where the current goal is, for a compass or a marker on screen.
    pub fn goal_position(&self) -> Option<Vec3> {
        if let Some((_, at)) = self.guide_goal() {
            return at;
        }
        let pos = self.player_pos();
        let world = &self.base.world;
        let person = |tree: &str| {
            let (id, _) = world.npcs.iter().find(|(_, n)| n.dialogue_id == tree)?;
            world.transforms.get(id).map(|t| t.position)
        };
        if self.director.facts.has_flag("ready_for_abyss") {
            let (id, _) = world.extraction_gates.iter().next()?;
            return world.transforms.get(id).map(|t| t.position);
        }
        match self.director.beat {
            PrologueBeat::OrdinaryDay => person("watchman_intro"),
            PrologueBeat::RiftOpens if self.outside() => {
                let gates = self.base.spec.siren_gates.iter();
                gates
                    .filter(|g| g.shuts_on_siren)
                    .map(|g| Vec3::new(g.center.x, 0.0, g.center.z))
                    .min_by(|a, b| a.distance(pos).total_cmp(&b.distance(pos)))
            }
            PrologueBeat::RiftOpens => self.base.spec.nearest_marker("checkpoint", pos, 0.0),
            PrologueBeat::StalkerChase => person("tailor_captain_arrival"),
            PrologueBeat::TailorsArrive if self.goal() != "goal.s2.medic" => {
                person("tailor_captain_arrival")
            }
            _ => person("quarantine_medic_exam"),
        }
    }

    fn rift_anchor(&self) -> Vec3 {
        self.base
            .world
            .rift_portals
            .keys()
            .next()
            .map_or(Vec3::ZERO, |id| self.base.world.transforms[id].position)
    }

    /// Makes the open Rift visible: portal, stitching glow and light.
    fn show_rift(&mut self, strength: f32) {
        let world = &mut self.base.world;
        for (eid, rift) in &mut world.rift_portals {
            rift.active = true;
            if let Some(style) = world.styles.get_mut(eid) {
                style.ember_intensity = 2.0 * strength;
            }
            let light_name = world.names.get(eid).map(|n| format!("{}_light", n.0));
            if let Some(name) = light_name
                && let Some((lid, _)) = world.names.iter().find(|(_, n)| n.0 == name)
                && let Some(light) = world.lights.get_mut(lid)
            {
                light.intensity = 2.6 * strength;
            }
        }
    }

    fn tear_open(&mut self, audio: &mut impl AudioSink) {
        self.rift_sound_played = true;
        self.director.rift_active = true;
        self.show_rift(1.0);
        let volume = if self.guide.active { guide::FAR_SOUND } else { 1.0 };
        audio.play_3d(AudioCue::RiftTearOpen, self.rift_anchor(), volume, 0.0);
        self.base.impact(0.8);
        self.base.toast("toast.rift_opened");
    }

    fn release_drone(&mut self, audio: &mut impl AudioSink) {
        self.drone_out = true;
        self.wake_roamers();
        if let Some(id) = self.monster(MonsterKind::Drone) {
            let player = self.player_pos();
            let at = self.marker("drone_spawn");
            let yaw = (at.x - player.x).atan2(at.z - player.z);
            wake_monster(&mut self.base.world, id, at, yaw);
            // It needs a moment to find its feet.
            self.base
                .world
                .monsters
                .get_mut(&id)
                .unwrap()
                .brain
                .patrol_wait = 1.2;
            audio.play_3d(AudioCue::MonsterGrowl, at, 0.9, 0.05);
        }
    }

    fn release_stalker(&mut self, audio: &mut impl AudioSink) {
        let player = self.player_pos();
        let talked = self
            .base
            .world
            .npcs
            .iter()
            .filter(|(_, n)| n.talked)
            .filter_map(|(id, _)| self.base.world.names.get(id).map(|n| n.0.clone()))
            .collect();
        let mut director = self.director.clone();
        director.beat = PrologueBeat::RiftOpens;
        let spec = &self.base.spec;
        let at = spec
            .nearest_marker("stalker_spawn", player, STALKER_DISTANCE_M)
            .unwrap_or_else(|| self.marker("stalker_spawn"));
        self.checkpoint = Some(Checkpoint {
            place: self.marker("checkpoint"),
            director,
            talked,
            drone_dead: self
                .monster(MonsterKind::Drone)
                .is_none_or(|id| !self.base.world.monsters[&id].alive),
            bells: self.base.world.players[&self.player_id()].bells_remaining,
            notebook: self.base.notebook.clone(),
        });

        if let Some(id) = self.monster(MonsterKind::Stalker) {
            let yaw = (at.x - player.x).atan2(at.z - player.z);
            wake_monster(&mut self.base.world, id, at, yaw);
            let m = self.base.world.monsters.get_mut(&id).unwrap();
            m.alert = AlertState::Suspicious;
            m.suspicion = uc_ai::NOTICE_SPOTTED;
            m.last_known_pos = Some(player);
            m.search_timer = 4.5;
            m.brain.reaction = STALKER_ROAR_S;
            m.brain.chase_speed_mult = CHASE_HASTE;
        }
        audio.play_3d(AudioCue::MonsterGrowl, at, 1.0, 0.0);
        audio.play_3d(AudioCue::RiftTearOpen, at, 0.7, 0.1);
        self.base.impact(0.6);
        self.base.toast("toast.stalker_emerges");
    }

    /// Keeps the chase a chase over long streets. Breaking sight and hiding still shakes it off.
    fn step_hunt(&mut self) {
        if self.base.spec.calm_limit_s.is_none() {
            return;
        }
        self.hunt_clock += FIXED_DT;
        if self.hunt_clock < HUNT_EVERY_S {
            return;
        }
        self.hunt_clock = 0.0;
        let player = self.player_pos();
        let hidden = self.base.world.players[&self.player_id()].hidden_factor >= HIDDEN_ENOUGH;
        if let Some(id) = self.monster(MonsterKind::Stalker)
            && !hidden
        {
            let m = self.base.world.monsters.get_mut(&id).unwrap();
            let free = m.alive && m.stagger_timer <= 0.0 && m.brain.reaction <= 0.0;
            if free {
                m.alert = AlertState::Chasing;
                m.last_known_pos = Some(player);
                // Enough to run on without sight until the next whiff.
                m.search_timer = uc_ai::SEARCH_DURATION_S + HUNT_EVERY_S;
            }
        }
    }

    /// The Tailors' line: whatever follows the player there is caught and taken apart.
    fn step_tailors(&mut self, audio: &mut impl AudioSink) {
        if !self.tailors_met {
            self.tailors_met = true;
            self.beat_clock = 0.0;
            let stalker_dead = self
                .monster(MonsterKind::Stalker)
                .is_none_or(|id| !self.base.world.monsters[&id].alive);
            if stalker_dead {
                self.director.facts.set_bool("killed_stalker", true);
                self.stalker_settled = true;
                self.base.toast("toast.tailors_unneeded");
            }
        }
        self.beat_clock += FIXED_DT;
        // Lost on the way: the captain does not wait for it for ever.
        if self.beat_clock >= THREAD_LATEST_S && !self.stalker_settled {
            let lost = self.monster(MonsterKind::Stalker);
            self.stalker_settled = lost.is_none_or(|id| self.base.world.monsters[&id].brain.dormant);
        }

        let story = [
            self.monster(MonsterKind::Drone),
            self.monster(MonsterKind::Stalker),
        ];
        let caught: Vec<(EntityId, MonsterKind, Vec3)> = self
            .base
            .world
            .monsters
            .iter()
            .filter(|(_, m)| m.alive && !m.brain.dormant && !m.brain.pinned)
            .map(|(&id, m)| (id, m.kind, self.base.world.transforms[&id].position))
            .filter(|(id, _, pos)| {
                self.base.spec.in_area("thread_line", *pos)
                    || (self.beat_clock >= THREAD_LATEST_S && story.contains(&Some(*id)))
            })
            .collect();
        for (id, kind, pos) in caught {
            let m = self.base.world.monsters.get_mut(&id).unwrap();
            m.brain.pinned = true;
            m.brain.attack_windup = 0.0;
            m.alert = AlertState::Staggered;
            m.stagger_timer = UNPICK_S;
            self.unpicking.push((id, UNPICK_S));
            if kind == MonsterKind::Stalker {
                audio.play_3d(AudioCue::TailorStitch, pos, 0.95, 0.02);
                self.base.impact(0.85);
                self.base.toast("toast.tailors_arrived");
            }
        }

        let mut done = Vec::new();
        for (id, left) in &mut self.unpicking {
            *left -= FIXED_DT;
            if *left <= 0.0 {
                done.push(*id);
            }
        }
        self.unpicking.retain(|(_, left)| *left > 0.0);
        for id in done {
            // The Tailors' kill, not the player's: no Remnant and no credit.
            let pos = self.base.world.transforms[&id].position;
            if let Some(m) = self.base.world.monsters.get_mut(&id) {
                kill_monster(m);
                if m.kind == MonsterKind::Stalker {
                    self.stalker_settled = true;
                } else if self.stalker_settled {
                    self.base.toast("toast.drone_unpicked");
                }
            }
            audio.play_3d(AudioCue::TailorStitch, pos, 0.7, 0.05);
        }
    }

    fn step_contagion_dread(&mut self, audio: &mut impl AudioSink) {
        let ready = self.director.facts.has_flag("ready_for_abyss");
        // Once the seam is open it pulls: the last steps are the worst ones.
        let pull = if ready { 4.0 } else { 1.0 };
        self.director.step_contagion(FIXED_DT * pull);
        let level = self.director.contagion_intensity;
        let (stage, key) = match level {
            l if l >= 1.0 => (4, "toast.contagion_collapse"),
            l if l >= 0.7 => (3, "toast.contagion_bell"),
            l if l >= 0.35 => (2, "toast.contagion_names"),
            _ => (1, "toast.contagion_rising"),
        };
        if stage > self.dread_stage {
            self.dread_stage = stage;
            if stage == 4 && !ready {
                // Nobody diagnosed it in time. The seam opens all the same.
                self.director.facts.set_bool("ready_for_abyss", true);
                self.base.toast(key);
            } else if stage < 4 && self.ending.is_none() {
                self.base.toast(key);
            }
        }
        self.heartbeat_timer -= FIXED_DT;
        if self.heartbeat_timer <= 0.0 {
            let vol = (0.45 + level * 0.5).clamp(0.4, 0.95);
            audio.play_3d(AudioCue::HeartbeatContagion, self.player_pos(), vol, 0.0);
            self.heartbeat_timer = (1.6 - level * 0.75).max(0.75);
        }
    }

    fn step_life(&mut self) {
        let (player, rift) = (self.player_pos(), self.rift_anchor());
        let base = &mut self.base;
        self.life
            .step(&mut base.world, &base.nav, player, rift, self.active_npc);
    }

    /// NPCs look at the player who stands in front of them.
    fn turn_npcs(&mut self) {
        let player = self.player_pos();
        for id in self.base.world.npcs.keys() {
            if self.life.is_busy(*id) {
                continue;
            }
            let Some(tf) = self.base.world.transforms.get_mut(id) else {
                continue;
            };
            let dist = flat_distance(tf.position, player);
            if dist > 4.5 || dist < 0.2 {
                continue;
            }
            let yaw = (tf.position.x - player.x).atan2(tf.position.z - player.z);
            tf.rotation = tf
                .rotation
                .slerp(uc_core::Quat::from_rotation_y(yaw), 0.08)
                .normalize();
        }
    }

    /// The captain has no time to talk while something is still thrashing in the thread.
    fn can_talk(&self, tree_id: &str) -> bool {
        tree_id != "tailor_captain_arrival" || (self.stalker_settled && self.unpicking.is_empty())
    }

    /// Closest thing worth a second look: `(distance, name, text key)`.
    fn nearest_inspectable(&self, player_pos: Vec3) -> Option<(f32, &str, &str)> {
        self.base
            .spec
            .inspectables
            .iter()
            .map(|i| (i, flat_distance(i.position, player_pos)))
            .filter(|(i, d)| *d <= i.radius)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(i, d)| (d, i.name.as_str(), i.text_key.as_str()))
    }

    /// Whoever can be talked to from here: `(distance, npc, dialogue tree)`.
    fn nearest_npc(&self, player_pos: Vec3, max_dist: f32) -> Option<(f32, EntityId, String)> {
        let yaw = self.base.world.players[&self.player_id()].yaw;
        let ahead = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        let wanted = self.person_wanted();
        let crowd = self.base.world.npcs.iter().filter_map(|(&id, npc)| {
            let at = self.base.world.transforms.get(&id)?.position;
            let d = flat_distance(at, player_pos);
            let here = d <= max_dist
                && at.y > SHELTER_Y
                && (at.y - player_pos.y).abs() < 1.5
                && self.can_talk(&npc.dialogue_id);
            // In a crowd it is the person the goal is about, or else the one in front.
            let aside = 1.0 - (at - player_pos).with_y(0.0).normalize_or_zero().dot(ahead);
            let rank = if !self.guide.active {
                d
            } else if wanted == Some(id) {
                d - max_dist
            } else {
                d + aside + if npc.talked { 1.0 } else { 0.0 }
            };
            here.then_some((rank, d, id, npc))
        });
        crowd
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, d, id, npc)| (d, id, npc.dialogue_id.clone()))
    }

    fn near_extraction_gate(&self, player_pos: Vec3) -> bool {
        for (&gid, g) in &self.base.world.extraction_gates {
            if !g.open {
                let pos = self.base.world.transforms[&gid].position;
                let d = (pos.x - player_pos.x).hypot(pos.z - player_pos.z);
                if d <= g.radius + 1.0 {
                    return true;
                }
            }
        }
        false
    }

    pub fn step_tick(&mut self, mut input: InputFrame, audio: &mut impl AudioSink) {
        if input.toggle_locale {
            self.base.hud.locale = match self.base.hud.locale {
                Locale::En => Locale::Uk,
                Locale::Uk => Locale::En,
            };
            input.toggle_locale = false;
        }
        if input.restart {
            self.restart();
            return;
        }
        if self.base.outcome != GameOutcome::Playing {
            audio.set_music_state(
                if self.base.outcome == GameOutcome::Defeated {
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
        let sprinting = input.sprint
            && input.move_axis != [0.0, 0.0]
            && self.base.world.players[&pid].stamina > 10.0;
        self.last_feel = self.game_feel.step(FIXED_DT, sprinting);
        if self.last_feel.hit_stop_active {
            // The picture freezes for a few frames; what the player presses must not be lost.
            hold_presses(&mut self.held_input, &input);
            audio.update(FIXED_DT);
            return;
        }
        let Some(mut input) = self.guide_input(input) else {
            audio.update(FIXED_DT);
            self.sync_hud();
            return;
        };
        let held = std::mem::take(&mut self.held_input);
        if !self.scene_playing() {
            hold_presses(&mut input, &held);
        }
        let pressed = input;

        // Ambient Edgewall radio lullaby leitmotif during OrdinaryDay.
        if self.director.beat == PrologueBeat::OrdinaryDay {
            self.radio_timer -= FIXED_DT;
            if self.radio_timer <= 0.0 {
                let radio_pos = self
                    .base
                    .world
                    .names
                    .iter()
                    .find(|(_, n)| n.0 == "market_radio_post")
                    .and_then(|(id, _)| self.base.world.transforms.get(id))
                    .map(|t| t.position)
                    .unwrap_or_else(|| self.player_pos());
                audio.play_3d(AudioCue::RadioLullaby, radio_pos, 0.55, 0.0);
                if !self.director.facts.has_flag("heard_radio_lullaby") {
                    self.base.toast("toast.radio_lullaby");
                }
                self.director.facts.set_bool("heard_radio_lullaby", true);
                self.radio_timer = 7.5;
            }
        }

        let was_reading = self.reading.is_some();
        if was_reading && (input.interact || self.scene_playing()) {
            self.put_down_note();
        }
        let locked = self.active_dialogue.is_some()
            || self.ending.is_some()
            || self.scene_playing()
            || was_reading;
        if self.active_dialogue.is_some() {
            // Keys 1-4 pick a reply. With a single reply, E does too.
            let only_reply = input.interact && self.active_option_keys.len() == 1;
            if let Some(choice) = input.dialogue_choice.or(only_reply.then_some(1)) {
                self.handle_dialogue_choice(choice, audio);
            }
        } else if self.ending.is_none() && !locked && input.interact {
            input.interact = !self.interact(audio);
        }
        // Nobody walks, and nobody is hunted or hurt, in the middle of a conversation.
        let busy = self.active_dialogue.is_some() || self.reading.is_some();
        self.base.threats_paused = busy || self.ending.is_some() || locked;
        if self.base.threats_paused {
            let look_delta = input.look_delta;
            input = InputFrame {
                look_delta,
                ..Default::default()
            };
        }

        // Contagion bends the player's path a little, but never moves someone standing still.
        if self.director.contagion_intensity > 0.25 && input.move_axis != [0.0, 0.0] {
            let sway_amt = (self.director.contagion_intensity - 0.25) * 0.22;
            let wave = ((self.base.tick as f32) * 0.06).sin();
            input.move_axis[0] = (input.move_axis[0] + wave * sway_amt).clamp(-1.0, 1.0);
        }

        if self.guide.active {
            self.guide_mood();
        }
        let impacts_before = self.base.impact_seq;
        self.base.step_tick(input, audio);
        self.step_life();
        self.turn_npcs();
        self.guide_step(&pressed, audio);
        if !self.base.threats_paused && self.base.outcome == GameOutcome::Playing {
            self.step_beats(audio);
        }
        if let Some(left) = &mut self.ending {
            *left -= FIXED_DT;
            if *left <= 0.0 {
                let _ = self.project_to_kar_velen(audio);
                return;
            }
        }
        if self.base.impact_seq != impacts_before {
            self.game_feel
                .trigger_impact(self.base.impact_power, &self.accessibility);
        }

        self.sync_hud();
    }

    /// Handles E. Returns whether the press was used.
    fn interact(&mut self, audio: &mut impl AudioSink) -> bool {
        let pos = self.player_pos();
        let ready = self.director.facts.has_flag("ready_for_abyss");
        let at_gate = self.near_extraction_gate(pos);
        if at_gate && ready {
            self.ending = Some(ENDING_S);
            audio.play_3d(AudioCue::RadioLullaby, pos, 0.9, 0.0);
            self.base.toast("toast.threshold_step");
            return true;
        }
        let npc = self.nearest_npc(pos, TALK_REACH_M);
        let found = self
            .nearest_inspectable(pos)
            .map(|(d, name, key)| (d, format!("saw_{name}"), key.to_owned()));
        let other = npc.as_ref().map_or(f32::INFINITY, |n| n.0);
        let other = other.min(found.as_ref().map_or(f32::INFINITY, |f| f.0));
        if self.use_fixture(other, audio) {
            return true;
        }
        match (npc, found) {
            (Some((npc_dist, _, _)), Some((d, fact, key))) if d < npc_dist => {
                self.look_at(&fact, &key, audio);
            }
            (Some((_, npc_id, tree)), _) => self.open_dialogue(npc_id, tree, audio),
            (None, Some((_, fact, key))) => self.look_at(&fact, &key, audio),
            (None, None) if at_gate => self.base.toast("toast.threshold_closed"),
            (None, None) => return false,
        }
        true
    }

    fn look_at(&mut self, fact: &str, text_key: &str, audio: &mut impl AudioSink) {
        let found = self.base.spec.inspectables.iter();
        let supplies = found
            .filter(|i| fact.strip_prefix("saw_") == Some(i.name.as_str()))
            .map(|i| (i.bells, i.heal))
            .next();
        if let Some((bells, heal)) = supplies
            && !self.director.facts.has_flag(fact)
        {
            let pid = self.player_id();
            let player = self.base.world.players.get_mut(&pid).unwrap();
            player.bells_remaining += bells;
            player.health = (player.health + heal).min(player.max_health);
        }
        self.director.facts.set_bool(fact, true);
        let named = |i: &uc_world::InspectableSpec| fact.strip_prefix("saw_") == Some(&i.name);
        let page = (self.base.spec.inspectables.iter()).position(|i| named(i) && !i.note.is_empty());
        if page.is_some() {
            // The window turns the page itself.
            self.reading = page;
            return;
        }
        self.base.toast(text_key);
        audio.play_3d(AudioCue::DialogueClick, self.player_pos(), 0.5, 0.05);
    }

    /// Drives the six Edgewall beats. Every beat can be entered from anywhere, so running
    /// straight past everyone works too.
    fn step_beats(&mut self, audio: &mut impl AudioSink) {
        let guided = self.guide.active;
        if self.director.beat == PrologueBeat::OrdinaryDay && guided {
            self.name_district();
        } else if self.director.beat == PrologueBeat::OrdinaryDay {
            self.calm_clock += FIXED_DT;
            let limit = self.base.spec.calm_limit_s;
            if limit.is_some() {
                self.name_district();
            }
            if self.player_in("siren") || limit.is_some_and(|l| self.calm_clock >= l) {
                self.director.advance_to(PrologueBeat::RiftOpens);
            }
        }
        if self.director.beat.ordinal() >= PrologueBeat::RiftOpens.ordinal() && !self.drone_out {
            if self.beat_clock == 0.0 {
                self.sound_siren(audio);
            }
            self.beat_clock += FIXED_DT;
            let in_a_hurry = self.player_in("chase");
            if !self.rift_sound_played && (self.beat_clock >= TEAR_AT_S || in_a_hurry) {
                self.tear_open(audio);
            }
            if self.rift_sound_played && (self.beat_clock >= DRONE_AT_S || in_a_hurry) {
                self.release_drone(audio);
            }
        }

        self.step_siren();

        let mut max_esc = 0.0f32;
        let mut should_snapshot = false;
        for rift in self.base.world.rift_portals.values_mut() {
            if rift.active && !rift.sealed {
                rift.escalation_timer = (rift.escalation_timer + FIXED_DT).min(rift.max_escalation);
                let ratio = (rift.escalation_timer / rift.max_escalation.max(1.0)).clamp(0.0, 1.0);
                max_esc = max_esc.max(ratio);
                should_snapshot |= rift.escalation_timer >= rift.max_escalation;
            }
        }
        self.director.rift_escalation = max_esc;
        if should_snapshot && !self.director.abyss_snapshot_taken {
            self.force_abyss_snapshot();
        }

        if self.director.beat == PrologueBeat::RiftOpens
            && !guided
            && self.drone_out
            && self.player_in("chase")
        {
            self.release_stalker(audio);
            self.director.advance_to(PrologueBeat::StalkerChase);
        }
        if self.director.beat == PrologueBeat::StalkerChase {
            self.step_hunt();
        }
        if self.director.beat == PrologueBeat::StalkerChase && self.player_in("tailors_line") {
            self.director.advance_to(PrologueBeat::TailorsArrive);
        }
        if self.director.beat.ordinal() >= PrologueBeat::TailorsArrive.ordinal() {
            self.step_tailors(audio);
        }
        if self.director.beat == PrologueBeat::TailorsArrive && self.player_in("quarantine") {
            self.director.advance_to(PrologueBeat::QuarantineContagion);
        }
        if self.director.beat.ordinal() >= PrologueBeat::QuarantineContagion.ordinal() {
            self.step_contagion_dread(audio);
        }
        if self.director.facts.has_flag("ready_for_abyss") {
            let gate_ids: Vec<EntityId> =
                self.base.world.extraction_gates.keys().copied().collect();
            for gid in gate_ids {
                if let Some(style) = self.base.world.styles.get_mut(&gid)
                    && style.ember_intensity < 1.0
                {
                    style.ember_intensity = 1.65;
                    if self.dread_stage < 4 {
                        self.base.toast("toast.threshold_open");
                    }
                }
            }
            self.director.advance_to(PrologueBeat::AbyssThreshold);
        }
    }

    fn goal(&self) -> &'static str {
        if self.director.facts.has_flag("ready_for_abyss") {
            return "goal.s2.threshold";
        }
        let captain_done = self
            .base
            .world
            .npcs
            .values()
            .any(|n| n.dialogue_id == "tailor_captain_arrival" && n.talked);
        let city = self.base.spec.calm_limit_s.is_some();
        match self.director.beat {
            PrologueBeat::OrdinaryDay if city => "goal.s2.city_calm",
            PrologueBeat::OrdinaryDay => "goal.s2.market",
            PrologueBeat::RiftOpens if self.outside() => "goal.s2.get_inside",
            PrologueBeat::RiftOpens if !self.rift_sound_played => "goal.s2.siren",
            PrologueBeat::RiftOpens => self.base.threat_goal().unwrap_or(if city {
                "goal.s2.city_plaza"
            } else {
                "goal.s2.plaza"
            }),
            PrologueBeat::StalkerChase => {
                let stalker = self
                    .monster(MonsterKind::Stalker)
                    .map(|id| &self.base.world.monsters[&id]);
                match stalker.map(|m| (m.alert, m.brain.reaction > 0.0)) {
                    Some((AlertState::Chasing, _) | (AlertState::Suspicious, true)) => {
                        "goal.s2.run"
                    }
                    Some((AlertState::Searching, _)) => "goal.stay_hidden",
                    _ if city => "goal.s2.city_north",
                    _ => "goal.s2.alley",
                }
            }
            PrologueBeat::TailorsArrive if !self.can_talk("tailor_captain_arrival") => {
                "goal.s2.behind_line"
            }
            PrologueBeat::TailorsArrive if !captain_done => "goal.s2.captain",
            _ => "goal.s2.medic",
        }
    }

    /// Puts away the page that is being read. Returns whether there was one.
    fn put_down_note(&mut self) -> bool {
        std::mem::take(&mut self.reading).is_some()
    }

    fn sync_hud(&mut self) {
        self.guide_hud();
        let pos = self.player_pos();
        let playing = self.base.outcome == GameOutcome::Playing;
        let calm = playing && self.ending.is_none() && !self.scene_playing();
        let goal = calm.then(|| match self.guide_goal() {
            Some((key, _)) => key,
            None => self.goal().to_owned(),
        });
        let bearing = goal.as_ref().and_then(|_| self.goal_position()).map(|target| {
            let to = target - pos;
            let yaw = self.base.world.players.get(&self.player_id()).map_or(0.0, |p| p.yaw);
            let turn = yaw - (-to.x).atan2(-to.z);
            let half = std::f32::consts::PI;
            [(turn + half).rem_euclid(std::f32::consts::TAU) - half, to.x.hypot(to.z)]
        });
        let npc = self.nearest_npc(pos, TALK_REACH_M);
        let npc_near = npc.as_ref().map(|n| n.0);
        let look = self.nearest_inspectable(pos).map(|(d, _, _)| d);
        let prompt = if self.active_dialogue.is_some() {
            Some("prompt.dialogue_choose")
        } else if !playing || self.ending.is_some() {
            None
        } else if self.near_extraction_gate(pos) && self.director.facts.has_flag("ready_for_abyss")
        {
            Some("prompt.enter_quarantine")
        } else {
            match (npc, look) {
                (Some((d, _, _)), Some(l)) if l < d => Some("prompt.inspect"),
                (Some(_), _) => Some("prompt.talk_npc"),
                (None, Some(_)) => Some("prompt.inspect"),
                (None, None) => self
                    .base
                    .hud
                    .context_prompt_key
                    .as_deref()
                    // The Threshold is not an ordinary gate.
                    .filter(|k| *k != "prompt.open_gate"),
            }
        }
        .map(str::to_owned);
        let other = npc_near.into_iter().chain(look).fold(f32::INFINITY, f32::min);
        let reading = self.reading.is_some();
        let usable = self.active_dialogue.is_none() && calm && !reading;
        let story = usable.then(|| self.guide_prompt(pos, other)).flatten();
        let prompt = if self.scene_playing() || reading { None } else { story.or(prompt) };

        let page = self.reading.and_then(|i| self.base.spec.inspectables.get(i));
        let page = page.and_then(|i| i.note.split_first());
        let note = page.map(|(title, body)| uc_ui::NoteCard {
            title_key: title.clone(),
            body_keys: body.to_vec(),
        });
        let hud = &mut self.base.hud;
        hud.note = note;
        hud.contagion_intensity = self.director.contagion_intensity;
        hud.rift_escalation = self.director.rift_escalation;
        hud.dialogue_active = self.active_dialogue.is_some();
        hud.dialogue_speaker_key = self.active_speaker_key.clone();
        hud.dialogue_text_key = self.active_text_key.clone();
        hud.dialogue_option_keys = self.active_option_keys.clone();
        hud.beat_label_key = Some(self.director.beat.locale_key().into());
        hud.objective_key = goal;
        hud.objective_bearing = bearing;
        hud.context_prompt_key = prompt;
    }
}

/// Merges button presses and mouse travel of `from` into `into`. Held keys are left alone.
fn hold_presses(into: &mut InputFrame, from: &InputFrame) {
    into.look_delta[0] += from.look_delta[0];
    into.look_delta[1] += from.look_delta[1];
    into.toggle_lantern ^= from.toggle_lantern;
    into.throw_bell |= from.throw_bell;
    into.interact |= from.interact;
    into.strike |= from.strike;
    into.dialogue_choice = into.dialogue_choice.or(from.dialogue_choice);
}

/// Which of the level's chase routes a bot runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotRoute {
    /// `route_main`: the short way.
    Main,
    /// `route_other`, where the level has one.
    Other,
}

/// [`run_prologue_bot_via`] on the main route.
pub fn run_prologue_bot(
    spec: &WorldSpec,
    dialogue: &DialogueBundle,
    background: HeroBackground,
    seed: RunSeed,
    max_ticks: u64,
) -> PrologueBotReport {
    run_prologue_bot_via(spec, dialogue, background, seed, max_ticks, BotRoute::Main)
}

/// Deterministic player that finishes the prologue under the player's own rules: it talks to
/// the watchman, runs a chase route, talks to the captain and the medic, and steps through
/// the Threshold.
pub fn run_prologue_bot_via(
    spec: &WorldSpec,
    dialogue: &DialogueBundle,
    background: HeroBackground,
    seed: RunSeed,
    max_ticks: u64,
    route: BotRoute,
) -> PrologueBotReport {
    /// A step that takes longer than this is given up on.
    const PATIENCE: u64 = 9000;
    const REPATH_TICKS: u64 = 15;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase {
        Watchman,
        Route(usize),
        Captain,
        Medic,
        Threshold,
    }

    let mut session = PrologueSession::new(spec.clone(), dialogue.clone(), background, seed);
    let mut audio = uc_audio::HeadlessAudioSink::new();
    let mut stops: Vec<Vec3> = Vec::new();
    if route == BotRoute::Other {
        stops.extend(spec.markers("route_other"));
    }
    if stops.is_empty() {
        stops.extend(spec.markers("route_main"));
    }
    let rope = (spec.destructibles.iter())
        .find(|d| matches!(d.spec.material, uc_destruct::MaterialClass::RopeAnchor))
        .map(|d| d.spec.id.clone());

    let mut phase = Phase::Watchman;
    let mut timer = 0u64;
    let mut choice_cooldown = 0u64;
    let mut attempts = 1u32;
    let mut path: Vec<Vec3> = Vec::new();
    let mut path_to = Vec3::ZERO;
    let mut path_age = REPATH_TICKS;

    for _ in 0..max_ticks {
        if session.base.outcome == GameOutcome::Victory {
            break;
        }
        if session.base.outcome == GameOutcome::Defeated {
            // Same second chance a player has: restart and resume from the checkpoint.
            if attempts >= 3 {
                break;
            }
            attempts += 1;
            session.step_tick(
                InputFrame {
                    restart: true,
                    ..Default::default()
                },
                &mut audio,
            );
            let pos = session.player_pos();
            let nearest = (0..stops.len())
                .min_by(|&a, &b| stops[a].distance(pos).total_cmp(&stops[b].distance(pos)));
            phase = Phase::Route(nearest.unwrap_or(0));
            timer = 0;
            path_age = REPATH_TICKS;
            continue;
        }
        timer += 1;
        choice_cooldown = choice_cooldown.saturating_sub(1);

        let pos = session.player_pos();
        let pid = session.player_id();
        let yaw = session.base.world.players[&pid].yaw;
        let mut input = InputFrame::default();

        if session.active_dialogue.is_some() {
            if choice_cooldown == 0 {
                // Always select option 1 (picks background-gated reply when present).
                input.dialogue_choice = Some(1);
                choice_cooldown = 6;
            }
            session.step_tick(input, &mut audio);
            continue;
        }

        let person = match phase {
            Phase::Watchman => Some(("watchman_intro", Phase::Route(0))),
            Phase::Captain => Some(("tailor_captain_arrival", Phase::Medic)),
            Phase::Medic => Some(("quarantine_medic_exam", Phase::Threshold)),
            _ => None,
        };
        let mut target = pos;
        let mut arrive_within = 0.25;
        if let Some((tree, next)) = person {
            let found = session
                .base
                .world
                .npcs
                .iter()
                .find(|(_, n)| n.dialogue_id == tree)
                .map(|(id, n)| (n.talked, session.base.world.transforms[id].position));
            match found {
                Some((false, at)) if timer <= PATIENCE => {
                    target = at;
                    arrive_within = 1.5;
                    if flat_distance(at, pos) <= 2.6 && choice_cooldown == 0 {
                        input.interact = true;
                        choice_cooldown = 4;
                    }
                }
                _ => {
                    phase = next;
                    timer = 0;
                }
            }
        } else if let Phase::Route(i) = phase {
            if let Some(&stop) = stops.get(i) {
                target = stop;
                if flat_distance(stop, pos) <= 1.0 || timer > PATIENCE {
                    phase = Phase::Route(i + 1);
                    timer = 0;
                }
            } else {
                phase = Phase::Captain;
                timer = 0;
            }
            // Drop the beam on the way past.
            let intact = (rope.as_ref()).is_some_and(|r| !session.base.support_graph.is_broken(r));
            input.interact = intact
                && spec
                    .markers("pull_rope")
                    .any(|m| flat_distance(m, pos) <= 1.3);
        } else {
            let gate = session.base.world.extraction_gates.keys().next();
            let at = gate.map_or(pos, |g| session.base.world.transforms[g].position);
            target = Vec3::new(at.x, 0.0, at.z);
            arrive_within = 1.0;
            input.interact = flat_distance(at, pos) <= 2.8;
        }

        path_age += 1;
        if path_age >= REPATH_TICKS || path_to != target {
            let found = session
                .base
                .nav
                .find_path(pos, target, NavAgentProfile::Human);
            path = found.unwrap_or_else(|| vec![target]);
            path_to = target;
            path_age = 0;
        }
        while path.len() > 1 && flat_distance(path[0], pos) <= 0.6 {
            path.remove(0);
        }
        let steer = path.first().copied().unwrap_or(target);
        let to_t = Vec3::new(steer.x - pos.x, 0.0, steer.z - pos.z);
        if to_t.length() > 0.25 && flat_distance(target, pos) > arrive_within {
            let mut dyaw = (-to_t.x).atan2(-to_t.z) - yaw;
            while dyaw > std::f32::consts::PI {
                dyaw -= std::f32::consts::TAU;
            }
            while dyaw < -std::f32::consts::PI {
                dyaw += std::f32::consts::TAU;
            }
            input.look_delta[0] = dyaw.clamp(-0.28, 0.28);
            input.move_axis = [0.0, 1.0];
            input.sprint =
                matches!(phase, Phase::Route(_)) && session.base.world.players[&pid].stamina > 30.0;
        }

        session.step_tick(input, &mut audio);
    }

    bot_report(&session, spec, background, seed, attempts)
}

fn bot_report(
    session: &PrologueSession,
    spec: &WorldSpec,
    background: HeroBackground,
    seed: RunSeed,
    attempts: u32,
) -> PrologueBotReport {
    let final_pos = session.player_pos();
    let npcs_talked = session
        .base
        .world
        .npcs
        .values()
        .filter(|n| n.talked)
        .count() as u32;
    let facts_count = session.director.facts.to_string_map().len();

    PrologueBotReport {
        world: spec.name.clone(),
        background: background.id_str().into(),
        seed: seed.0,
        victory: session.base.outcome == GameOutcome::Victory,
        defeated: session.base.outcome == GameOutcome::Defeated,
        ticks: session.base.tick,
        final_hash: format!("{:016x}", session.state_hash()),
        final_beat: session.director.beat.locale_key().into(),
        abyss_snapshot_taken: session.director.abyss_snapshot_taken,
        projected_to_trial: session.director.projected_to_trial,
        contagion_intensity: session.director.contagion_intensity,
        npcs_talked,
        facts_count,
        traps_triggered: session.base.traps_triggered,
        attempts,
        imprint: session.base.imprint.readings(),
        final_player_pos: [final_pos.x, final_pos.y, final_pos.z],
    }
}
