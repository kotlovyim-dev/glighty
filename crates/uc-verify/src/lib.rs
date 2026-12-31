//! Headless verification helpers and Phase 0 automated invariant test suite.

use std::collections::BTreeMap;

use uc_core::{FIXED_DT, RunSeed, Vec3, WorldId};
use uc_ecs::InputFrame;
use uc_physics::step_player_movement;
use uc_world::{WorldSpec, instantiate_world};

/// Runs a deterministic scripted input sequence for `ticks` and returns final `state_hash`.
pub fn run_deterministic_sim(spec: &WorldSpec, seed: RunSeed, ticks: u64) -> (u64, Vec3, f32) {
    let (mut world, mut physics, _graph, _journal) = instantiate_world(spec, WorldId(1));
    let player_id = world.primary_player().expect("world must spawn a player");

    for t in 0..ticks {
        let phase = (t as f32 + (seed.0 % 17) as f32) * 0.05;
        let input = InputFrame {
            move_axis: [phase.sin() * 0.35, 1.0],
            look_delta: [0.002 * phase.cos(), 0.0],
            sprint: (t / 60) % 2 == 0,
            crouch: (t / 90) % 3 == 2,
            toggle_lantern: t == 120,
            ..Default::default()
        };
        step_player_movement(&mut world, &mut physics, player_id, input, FIXED_DT);
    }
    let pos = world.transforms[&player_id].position;
    let stamina = world.players[&player_id].stamina;
    (world.state_hash(), pos, stamina)
}

/// Checks localization key parity between `en.json` (primary) and `uk.json` (secondary).
pub fn check_locale_parity(
    en_json: &str,
    uk_json: &str,
) -> Result<usize, Vec<String>> {
    let en: BTreeMap<String, String> =
        serde_json::from_str(en_json).map_err(|e| vec![format!("invalid en.json: {e}")])?;
    let uk: BTreeMap<String, String> =
        serde_json::from_str(uk_json).map_err(|e| vec![format!("invalid uk.json: {e}")])?;
    let mut errs = Vec::new();
    for (k, v) in &en {
        if v.trim().is_empty() {
            errs.push(format!("en.json key '{k}' is empty"));
        }
        match uk.get(k) {
            None => errs.push(format!("uk.json missing key '{k}'")),
            Some(uv) if uv.trim().is_empty() => errs.push(format!("uk.json key '{k}' is empty")),
            Some(_) => {}
        }
    }
    for k in uk.keys() {
        if !en.contains_key(k) {
            errs.push(format!("uk.json contains orphan key '{k}' not in en.json"));
        }
    }
    if errs.is_empty() {
        Ok(en.len())
    } else {
        Err(errs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::path::PathBuf;
    use uc_core::{
        DeterministicRng, FactKey, GiftTier, KillMethod, MonsterIntel, PlaystyleAxis, RemnantRoll,
        RiftCategory, SkillId, WalkthroughProfile, ZoneId,
    };
    use uc_destruct::{CausalSource, DestructibleSpec, DestructionJournal, MaterialClass, SupportGraph};
    use uc_realm::{RealmInstance, RealmKind, RealmRegistry, RealmState, SoulBridge};
    use uc_skills::{SkillBlueprint, SkillForge, validate_skill};
    use uc_world::{WorldValidator, ZoneConnector, ZoneSpec};

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
    }

    #[test]
    fn replay_determinism_matches_bit_for_bit() {
        let path = repo_root().join("games/unquenched/worlds/phase0_greybox.ron");
        let spec = WorldSpec::load_ron(&path).expect("load phase0_greybox.ron");
        let (h1, p1, s1) = run_deterministic_sim(&spec, RunSeed(42), 300);
        let (h2, p2, s2) = run_deterministic_sim(&spec, RunSeed(42), 300);
        assert_eq!(h1, h2);
        assert_eq!(p1, p2);
        assert_eq!(s1, s2);
    }

    #[test]
    fn world_validator_accepts_phase0_and_rejects_bad_worlds() {
        let path = repo_root().join("games/unquenched/worlds/phase0_greybox.ron");
        let spec = WorldSpec::load_ron(&path).expect("load phase0_greybox.ron");
        let report = WorldValidator::validate(&spec);
        assert!(report.valid, "unexpected errors: {:?}", report.errors);

        // Disconnected objective zone & low doorway clearance must fail.
        let mut bad = spec.clone();
        bad.zones.push(ZoneSpec {
            id: ZoneId::new("island"),
            danger_tier: RiftCategory::Wound,
            has_stalker: true,
            bounds_min: Vec3::new(50.0, 0.0, 50.0),
            bounds_max: Vec3::new(60.0, 5.0, 60.0),
        });
        bad.objective_zone = ZoneId::new("island");
        bad.connectors.push(ZoneConnector {
            from: spec.spawn_zone.clone(),
            to: spec.spawn_zone.clone(),
            width: 0.5,
            height: 1.5,
            kind: "tiny_crack".into(),
            bidirectional: true,
        });
        let bad_report = WorldValidator::validate(&bad);
        assert!(!bad_report.valid);
        assert!(bad_report.errors.iter().any(|e| e.contains("unreachable")));
        assert!(bad_report.errors.iter().any(|e| e.contains("human clearance")));
    }

    #[test]
    fn realm_snapshot_preserves_destruction_journal_and_soul_bridge() {
        let path = repo_root().join("games/unquenched/worlds/phase0_greybox.ron");
        let spec = WorldSpec::load_ron(&path).expect("load phase0_greybox.ron");
        let (world, _phys, mut graph, mut journal) = instantiate_world(&spec, WorldId(1));

        let events = graph.sever_node("rope_anchor_01", CausalSource::PlayerTrap, &mut journal);
        assert!(!events.is_empty());
        assert!(journal.is_broken("rope_anchor_01"));

        let mut registry = RealmRegistry::new();
        let reality_id = registry.register(RealmInstance {
            state: RealmState::Active,
            kind: RealmKind::Reality,
            spec_name: spec.name.clone(),
            world,
            journal,
        });

        let abyss_id = registry
            .snapshot_to_abyss(reality_id, "edgewall_abyss_echo", RiftCategory::Wound, Vec3::ZERO)
            .expect("snapshot_to_abyss");
        assert!(registry.get(abyss_id).unwrap().journal.is_broken("rope_anchor_01"));
        assert_eq!(registry.get(abyss_id).unwrap().kind, RealmKind::Abyss);

        let mut bridge = SoulBridge {
            facts: BTreeMap::new(),
            death_cracks: 1,
            cores_absorbed: 2,
            profile: WalkthroughProfile::new(RunSeed(7)),
            active_skills: vec![SkillId::new("gift_webwork")],
        };
        bridge
            .facts
            .insert(FactKey::new("saw_canon_death"), "true".into());

        let (trial_world, _tp, _tg, trial_journal) = instantiate_world(&spec, WorldId(99));
        let trial_id = registry
            .project_to_trial(
                reality_id,
                RealmInstance {
                    state: RealmState::Active,
                    kind: RealmKind::Trial,
                    spec_name: "kar_velen".into(),
                    world: trial_world,
                    journal: trial_journal,
                },
                "kar_velen",
                bridge.clone(),
            )
            .expect("project_to_trial");
        assert_eq!(registry.get(reality_id).unwrap().state, RealmState::FrozenSnapshot);
        assert_eq!(registry.get(trial_id).unwrap().state, RealmState::Active);
        assert_eq!(registry.soul_bridge.as_ref().unwrap().death_cracks, 1);
    }

    #[test]
    fn support_graph_cascades_and_handles_cycles_safely() {
        let mut graph = SupportGraph::new();
        for id in ["a", "b", "c"] {
            graph.insert_node(DestructibleSpec {
                id: id.into(),
                material: MaterialClass::Wood,
                structural_hp: 10.0,
                impulse_threshold: 5.0,
                flammability: 0.8,
            });
        }
        assert!(graph.add_support_edge("a", "b"));
        assert!(graph.add_support_edge("b", "c"));
        // Deliberate cycle c -> a must not loop infinitely.
        assert!(graph.add_support_edge("c", "a"));

        let mut journal = DestructionJournal::new();
        let events = graph.apply_damage("a", 12.0, CausalSource::Fire, &mut journal);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].node_id, "a");
        assert_eq!(events[0].cause, CausalSource::Fire);
        assert_eq!(events[1].cascaded_from.as_deref(), Some("a"));
        assert_eq!(events[2].cascaded_from.as_deref(), Some("b"));
        assert_eq!(journal.len(), 3);

        // Re-damaging broken nodes is a no-op.
        assert!(graph.apply_damage("a", 10.0, CausalSource::Fire, &mut journal).is_empty());
    }

    #[test]
    fn remnant_roll_matches_plan_table() {
        let mut rng = DeterministicRng::new(RunSeed(12345));

        let drone = RemnantRoll {
            rift_power: RiftCategory::Scratch,
            intel: MonsterIntel::Drone,
            is_heart_of_rift: false,
            consecutive_misses: 0,
            kill_method: KillMethod::Direct,
        };
        assert!((drone.power() - 10.0).abs() < 0.001);
        assert_eq!(drone.trait_slots(), (0, false));
        assert!((drone.drop_chance() - 0.25).abs() < 0.001);

        let stalker = RemnantRoll {
            rift_power: RiftCategory::Wound,
            intel: MonsterIntel::Stalker,
            is_heart_of_rift: false,
            consecutive_misses: 2,
            kill_method: KillMethod::Fire,
        };
        assert!((stalker.power() - 26.0).abs() < 0.001);
        assert_eq!(stalker.trait_slots(), (1, false));
        assert!((stalker.drop_chance() - 0.45).abs() < 0.001);
        assert_eq!(stalker.evaluate(&mut rng).affix_tag, "ember_burn");

        let deceiver = RemnantRoll {
            rift_power: RiftCategory::Chasm,
            intel: MonsterIntel::Deceiver,
            is_heart_of_rift: false,
            consecutive_misses: 0,
            kill_method: KillMethod::Unseen,
        };
        assert!((deceiver.power() - 58.0).abs() < 0.001);
        assert_eq!(deceiver.trait_slots(), (1, false));
        assert_eq!(deceiver.evaluate(&mut rng).affix_tag, "silence");

        let heart = RemnantRoll {
            rift_power: RiftCategory::TheEnd,
            intel: MonsterIntel::TheNameless,
            is_heart_of_rift: true,
            consecutive_misses: 0,
            kill_method: KillMethod::FallOrCrush,
        };
        assert_eq!(heart.trait_slots(), (3, true));
        let out = heart.evaluate(&mut rng);
        assert!(out.dropped);
        assert_eq!(out.drop_chance, 1.0);
        assert_eq!(out.affix_tag, "weight");
    }

    #[test]
    fn base_gifts_and_prices_ron_validate_cleanly() {
        let path = repo_root().join("games/unquenched/data/skills/base_gifts.ron");
        let text = std::fs::read_to_string(&path).expect("read base_gifts.ron");
        let skills: Vec<SkillBlueprint> = ron::from_str(&text).expect("parse base_gifts.ron");
        assert_eq!(skills.len(), 10, "expected 5 base Gifts + 5 base Prices");
        for sk in &skills {
            if let Err(errs) = validate_skill(sk) {
                panic!("skill '{}' failed validation: {errs:?}", sk.id.0);
            }
        }
    }

    #[test]
    fn locale_en_uk_parity_holds() {
        let en = std::fs::read_to_string(repo_root().join("games/unquenched/locale/en.json"))
            .expect("read en.json");
        let uk = std::fs::read_to_string(repo_root().join("games/unquenched/locale/uk.json"))
            .expect("read uk.json");
        let count = check_locale_parity(&en, &uk).expect("locale parity");
        assert!(count >= 60);
    }

    #[test]
    fn stage1_world_validates_cleanly() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let report = WorldValidator::validate(&spec);
        assert!(report.valid, "errors: {:?}", report.errors);
        assert!(report.warnings.is_empty(), "warnings: {:?}", report.warnings);
    }

    #[test]
    fn stage1_bot_completes_proving_ground_and_replays_deterministically() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let r1 = uc_sim::run_stage1_bot(&spec, RunSeed(42), 3600);
        let r2 = uc_sim::run_stage1_bot(&spec, RunSeed(42), 3600);
        assert_eq!(r1.final_hash, r2.final_hash);
        assert!(r1.victory, "bot failed to finish: {r1:?}");
        assert!(r1.traps_triggered >= 1, "expected at least 1 trap triggered: {r1:?}");
        assert_eq!(r1.remnants_collected, r1.remnants_dropped);
    }

    #[test]
    fn stage1_senses_respect_cover_occlusion_no_wallhack() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let session = uc_sim::Stage1Session::new(spec, RunSeed(42));
        let pid = session.player_id();
        let player = &session.world.players[&pid];
        let cfg = uc_ai::VisionConfig::for_kind(uc_core::MonsterKind::Stalker);
        // Player behind `start_broken_cart` vs monster on the far north side of the cart.
        let seen = uc_ai::can_see_player(
            Vec3::new(-1.65, 0.0, 12.2),
            std::f32::consts::PI,
            Vec3::new(-1.65, 0.0, 15.3),
            player,
            &session.physics,
            cfg,
        );
        assert!(!seen, "broken cart must block LOS honestly");
    }

    #[test]
    fn stage1_stalker_smashes_barricade_and_recarves_navmesh() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let mut session = uc_sim::Stage1Session::new(spec, RunSeed(42));
        let start = Vec3::new(0.0, 0.0, -1.8);
        let goal = Vec3::new(0.0, 0.0, -5.2);
        assert!(
            session
                .nav
                .blocking_dynamic_obstacle(start, goal, uc_nav::NavAgentProfile::Stalker)
                .as_deref()
                == Some("wood_barricade_01")
        );
        let collapsed = session.destruct_runtime.try_smash(
            &mut session.support_graph,
            "wood_barricade_01",
            22.0,
            CausalSource::MonsterSmash,
            &mut session.journal,
        );
        assert!(!collapsed.is_empty());
        session.nav.remove_obstacle("wood_barricade_01");
        session.nav.process_dirty_tiles(8);
        assert!(
            session
                .nav
                .blocking_dynamic_obstacle(start, goal, uc_nav::NavAgentProfile::Stalker)
                .is_none()
        );
        assert!(
            session
                .nav
                .find_path(start, goal, uc_nav::NavAgentProfile::Stalker)
                .is_some()
        );
    }

    #[test]
    fn stage1_traps_award_kill_method_remnants() {
        let mut inv = uc_loot::LootInventory::new();
        let mut rng = DeterministicRng::new(RunSeed(99));
        let burned = inv.resolve_monster_kill(
            RiftCategory::Wound,
            MonsterIntel::Stalker,
            true,
            KillMethod::Fire,
            &mut rng,
        );
        assert_eq!(burned.remnant.as_ref().unwrap().affix_tag, "ember_burn");
        let crushed = inv.resolve_monster_kill(
            RiftCategory::Wound,
            MonsterIntel::Stalker,
            true,
            KillMethod::FallOrCrush,
            &mut rng,
        );
        assert_eq!(crushed.remnant.as_ref().unwrap().affix_tag, "weight");
    }

    #[test]
    fn stage1_defeat_and_restart_resets_cleanly() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let mut session = uc_sim::Stage1Session::new(spec, RunSeed(42));
        let initial_hash = session.state_hash();
        let mut audio = uc_audio::HeadlessAudioSink::new();
        let pid = session.player_id();
        session.world.players.get_mut(&pid).unwrap().health = 0.0;
        session.outcome = uc_core::GameOutcome::Defeated;
        session.step_tick(
            InputFrame {
                restart: true,
                ..Default::default()
            },
            &mut audio,
        );
        assert_eq!(session.outcome, uc_core::GameOutcome::Playing);
        assert_eq!(session.tick, 0);
        assert_eq!(session.state_hash(), initial_hash);
    }

    #[test]
    fn stage1_audio_state_and_silence_ducking() {
        use uc_audio::AudioSink;
        let mut audio = uc_audio::HeadlessAudioSink::new();
        audio.set_music_state(uc_core::MusicState::Chase, 2.0);
        for _ in 0..90 {
            audio.update(FIXED_DT);
        }
        assert!(audio.music_weight(uc_core::MusicState::Chase) > 0.9);
        assert!(audio.music_duck_gain() < 0.35, "close monster must duck music");
    }

    proptest! {
        #[test]
        fn skill_forge_always_produces_valid_skills(
            seed in any::<u64>(),
            s0 in 0u32..100,
            s1 in 0u32..100,
            s2 in 0u32..100,
            s3 in 0u32..100,
            s4 in 0u32..100,
            tier_idx in 0usize..7,
            cracks in 0u32..12,
        ) {
            let mut profile = WalkthroughProfile::new(RunSeed(seed));
            for (axis, val) in PlaystyleAxis::ALL.into_iter().zip([s0, s1, s2, s3, s4]) {
                profile.record_axis(axis, val);
            }
            let tier = [
                GiftTier::Whisper,
                GiftTier::Echo,
                GiftTier::Voice,
                GiftTier::Call,
                GiftTier::Hymn,
                GiftTier::Testament,
                GiftTier::Absolute,
            ][tier_idx];
            let skill = SkillForge::synthesize(&profile, tier, cracks);
            prop_assert!(validate_skill(&skill).is_ok());
        }
    }
}
