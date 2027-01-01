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
pub fn check_locale_parity(en_json: &str, uk_json: &str) -> Result<usize, Vec<String>> {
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
mod city_tests;
#[cfg(test)]
mod story_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::path::PathBuf;
    use uc_core::{
        DeterministicRng, FactKey, GiftTier, KillMethod, MonsterIntel, PlaystyleAxis, RemnantRoll,
        RiftCategory, SkillId, WalkthroughProfile, ZoneId,
    };
    use uc_destruct::{
        CausalSource, DestructibleSpec, DestructionJournal, MaterialClass, SupportGraph,
    };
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
        assert!(
            bad_report
                .errors
                .iter()
                .any(|e| e.contains("human clearance"))
        );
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
            .snapshot_to_abyss(
                reality_id,
                "edgewall_abyss_echo",
                RiftCategory::Wound,
                Vec3::ZERO,
            )
            .expect("snapshot_to_abyss");
        assert!(
            registry
                .get(abyss_id)
                .unwrap()
                .journal
                .is_broken("rope_anchor_01")
        );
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
        assert_eq!(
            registry.get(reality_id).unwrap().state,
            RealmState::FrozenSnapshot
        );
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
        assert!(
            graph
                .apply_damage("a", 10.0, CausalSource::Fire, &mut journal)
                .is_empty()
        );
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
        assert!(
            report.warnings.is_empty(),
            "warnings: {:?}",
            report.warnings
        );
    }

    #[test]
    fn stage1_bot_completes_proving_ground_and_replays_deterministically() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let r1 = uc_sim::run_stage1_bot(&spec, RunSeed(42), 3600);
        let r2 = uc_sim::run_stage1_bot(&spec, RunSeed(42), 3600);
        assert_eq!(r1.final_hash, r2.final_hash);
        assert!(r1.victory, "bot failed to finish: {r1:?}");
        assert!(
            r1.traps_triggered >= 1,
            "expected at least 1 trap triggered: {r1:?}"
        );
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
    fn stage1_picked_up_remnant_keeps_its_rolled_traits() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        // Strike a Nameless-grade Drone from each side until the one the player faces dies.
        for offset in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let mut session = uc_sim::Stage1Session::new(spec.clone(), RunSeed(42));
            let mut audio = uc_audio::HeadlessAudioSink::new();
            let pid = session.player_id();
            let player_pos = session.world.transforms[&pid].position;
            let drone_id = session
                .world
                .monsters
                .iter()
                .find(|(_, m)| m.kind == uc_core::MonsterKind::Drone)
                .map(|(&id, _)| id)
                .expect("stage 1 has a Drone");
            session
                .world
                .transforms
                .get_mut(&drone_id)
                .unwrap()
                .position = player_pos + offset * 0.9;
            let drone = session.world.monsters.get_mut(&drone_id).unwrap();
            drone.intel = MonsterIntel::TheNameless;
            drone.hp = 0.01;
            session.loot.consecutive_misses = 100; // Guarantees the drop.
            session.step_tick(
                InputFrame {
                    strike: true,
                    ..Default::default()
                },
                &mut audio,
            );
            if session.monsters_killed == 0 {
                continue;
            }
            let pickup = session
                .world
                .remnant_pickups
                .values()
                .next()
                .expect("Remnant dropped")
                .clone();
            assert_eq!((pickup.trait_slots, pickup.has_unique_trait), (3, true));
            assert_eq!(pickup.kill_method, KillMethod::Direct);
            session.step_tick(
                InputFrame {
                    interact: true,
                    ..Default::default()
                },
                &mut audio,
            );
            let item = session
                .loot
                .equipped
                .get(&pickup.slot)
                .expect("Remnant equipped");
            assert_eq!((item.trait_slots, item.has_unique_trait), (3, true));
            assert_eq!(item.kill_method, KillMethod::Direct);
            assert_eq!(item.affix_tag, pickup.affix_tag);
            return;
        }
        panic!("no strike direction killed the Drone");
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
        assert!(
            audio.music_duck_gain() < 0.35,
            "close monster must duck music"
        );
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
                GiftTier::Murmur,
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

    #[test]
    fn stage2_world_validates_cleanly() {
        let path = repo_root().join("games/unquenched/worlds/stage2_edgewall_prologue.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage2_edgewall_prologue.ron");
        let report = WorldValidator::validate(&spec);
        assert!(report.valid, "errors: {:?}", report.errors);
        assert!(
            report.warnings.is_empty(),
            "warnings: {:?}",
            report.warnings
        );
        assert_eq!(spec.zones.len(), 5);
        assert!(!spec.npcs.is_empty());
        assert!(!spec.rift_portals.is_empty());
    }

    #[test]
    fn stage2_prologue_dialogue_validates_with_locale() {
        let dlg_path = repo_root().join("games/unquenched/data/dialogue/prologue_edgewall.ron");
        let bundle =
            uc_narrative::DialogueBundle::load_ron(&dlg_path).expect("load prologue_edgewall.ron");
        bundle.validate().expect("dialogue validation");

        let en_raw = std::fs::read_to_string(repo_root().join("games/unquenched/locale/en.json"))
            .expect("read en.json");
        let uk_raw = std::fs::read_to_string(repo_root().join("games/unquenched/locale/uk.json"))
            .expect("read uk.json");
        let en: BTreeMap<String, String> = serde_json::from_str(&en_raw).expect("parse en.json");
        let uk: BTreeMap<String, String> = serde_json::from_str(&uk_raw).expect("parse uk.json");

        for key in bundle.collect_locale_keys() {
            assert!(
                en.contains_key(&key),
                "en.json missing dialogue key '{key}'"
            );
            assert!(
                uk.contains_key(&key),
                "uk.json missing dialogue key '{key}'"
            );
        }
    }

    #[test]
    fn stage2_glb_roundtrip_and_scale_check() {
        let lib = uc_anim::ProceduralMeshLibrary::builtin();
        assert_eq!(lib.len(), 28);
        for (name, expected_h) in [
            ("hero", Some(1.80)),
            ("watchman", Some(1.80)),
            ("tailor_captain", Some(1.90)),
            ("tailor_heavy", Some(1.92)),
            ("quarantine_medic", Some(1.78)),
            ("drone", Some(0.92)),
            ("stalker", Some(3.02)),
            ("rift_wound", Some(3.85)),
        ] {
            let asset = lib.get(name).expect("builtin asset missing");
            let bytes = uc_anim::encode_glb_bytes(asset).expect("encode glb");
            let reloaded = uc_anim::load_glb_bytes(&bytes).expect("load glb");
            let report = uc_anim::inspect_glb(&reloaded, expected_h);
            assert!(
                report.issues.is_empty(),
                "{name} issues: {:?}",
                report.issues
            );
            assert!(report.within_scale, "{name} scale report: {report:?}");
        }
    }

    #[test]
    fn stage2_prologue_bot_clears_all_three_backgrounds_deterministically() {
        let world_path = repo_root().join("games/unquenched/worlds/stage2_edgewall_prologue.ron");
        let dlg_path = repo_root().join("games/unquenched/data/dialogue/prologue_edgewall.ron");
        let spec = WorldSpec::load_ron(&world_path).expect("load stage2 world");
        let dlg = uc_narrative::DialogueBundle::load_ron(&dlg_path).expect("load dialogue");

        for bg in uc_core::HeroBackground::ALL {
            let r1 = uc_sim::run_prologue_bot(&spec, &dlg, bg, RunSeed(42), 5400);
            let r2 = uc_sim::run_prologue_bot(&spec, &dlg, bg, RunSeed(42), 5400);
            assert_eq!(r1.final_hash, r2.final_hash, "non-deterministic for {bg:?}");
            assert!(r1.victory, "{bg:?} failed: {r1:?}");
            assert!(
                r1.projected_to_trial,
                "{bg:?} did not project to Trial: {r1:?}"
            );
            assert!(r1.npcs_talked >= 2, "{bg:?} talked too few NPCs: {r1:?}");
        }
    }

    #[test]
    fn stage2_unsealed_rift_snapshots_edgewall_to_abyss_with_scars() {
        let world_path = repo_root().join("games/unquenched/worlds/stage2_edgewall_prologue.ron");
        let dlg_path = repo_root().join("games/unquenched/data/dialogue/prologue_edgewall.ron");
        let spec = WorldSpec::load_ron(&world_path).expect("load stage2 world");
        let dlg = uc_narrative::DialogueBundle::load_ron(&dlg_path).expect("load dialogue");
        let mut session =
            uc_sim::PrologueSession::new(spec, dlg, uc_core::HeroBackground::Scavenger, RunSeed(7));

        session.base.destruct_runtime.sever_and_record(
            &mut session.base.support_graph,
            "alley_rope_anchor",
            CausalSource::PlayerTrap,
            &mut session.base.journal,
        );
        let abyss_id = session.force_abyss_snapshot().expect("abyss snapshot");
        let abyss = session.registry.get(abyss_id).expect("abyss realm exists");
        assert_eq!(abyss.kind, RealmKind::Abyss);
        assert!(abyss.journal.is_broken("alley_rope_anchor"));
    }

    #[test]
    fn stage2_contagion_projects_to_trial_preserving_soul_bridge() {
        let world_path = repo_root().join("games/unquenched/worlds/stage2_edgewall_prologue.ron");
        let dlg_path = repo_root().join("games/unquenched/data/dialogue/prologue_edgewall.ron");
        let spec = WorldSpec::load_ron(&world_path).expect("load stage2 world");
        let dlg = uc_narrative::DialogueBundle::load_ron(&dlg_path).expect("load dialogue");
        let mut session =
            uc_sim::PrologueSession::new(spec, dlg, uc_core::HeroBackground::Medic, RunSeed(19));
        let mut audio = uc_audio::HeadlessAudioSink::new();

        session.director.facts.set_bool("met_tailors", true);
        session.director.facts.set_bool("contagion_diagnosed", true);
        let tid = session
            .project_to_kar_velen(&mut audio)
            .expect("project_to_kar_velen");
        assert_eq!(
            session.registry.get(session.reality_id).unwrap().state,
            RealmState::FrozenSnapshot
        );
        assert_eq!(session.registry.get(tid).unwrap().kind, RealmKind::Trial);
        let bridge = session.registry.soul_bridge.as_ref().expect("soul bridge");
        assert_eq!(
            bridge
                .facts
                .get(&FactKey::new("bg_selected"))
                .map(String::as_str),
            Some("medic")
        );
        assert_eq!(
            bridge
                .facts
                .get(&FactKey::new("met_tailors"))
                .map(String::as_str),
            Some("true")
        );
    }

    fn new_prologue(background: uc_core::HeroBackground) -> uc_sim::PrologueSession {
        let world_path = repo_root().join("games/unquenched/worlds/stage2_edgewall_prologue.ron");
        let dlg_path = repo_root().join("games/unquenched/data/dialogue/prologue_edgewall.ron");
        let spec = WorldSpec::load_ron(&world_path).expect("load stage2 world");
        let dlg = uc_narrative::DialogueBundle::load_ron(&dlg_path).expect("load dialogue");
        uc_sim::PrologueSession::new(spec, dlg, background, RunSeed(11))
    }

    fn step(session: &mut uc_sim::PrologueSession, input: InputFrame) {
        session.step_tick(input, &mut uc_audio::HeadlessAudioSink::new());
    }

    /// Walks a scripted player to `goal`. Returns whether it got there.
    fn walk_to(session: &mut uc_sim::PrologueSession, goal: Vec3, sprint: bool) -> bool {
        for _ in 0..900 {
            let pos = session.player_pos();
            if (pos.x - goal.x).hypot(pos.z - goal.z) < 0.6 {
                return true;
            }
            if session.base.outcome != uc_core::GameOutcome::Playing {
                return false;
            }
            let steer = session
                .base
                .nav
                .find_path(pos, goal, uc_nav::NavAgentProfile::Human)
                .and_then(|pts| {
                    pts.into_iter()
                        .find(|p| (p.x - pos.x).hypot(p.z - pos.z) > 0.6)
                })
                .unwrap_or(goal);
            let yaw = session.base.world.players[&session.player_id()].yaw;
            let mut turn = (pos.x - steer.x).atan2(pos.z - steer.z) - yaw;
            turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            step(
                session,
                InputFrame {
                    look_delta: [turn.clamp(-0.3, 0.3), 0.0],
                    move_axis: [0.0, 1.0],
                    sprint,
                    ..Default::default()
                },
            );
        }
        false
    }

    fn wait(session: &mut uc_sim::PrologueSession, ticks: u32) {
        for _ in 0..ticks {
            step(session, InputFrame::default());
        }
    }

    fn press_e(session: &mut uc_sim::PrologueSession) {
        step(
            session,
            InputFrame {
                interact: true,
                ..Default::default()
            },
        );
    }

    fn press_restart(session: &mut uc_sim::PrologueSession) {
        step(
            session,
            InputFrame {
                restart: true,
                ..Default::default()
            },
        );
    }

    /// Talks until the conversation ends, always giving the last reply on offer.
    fn talk_through(session: &mut uc_sim::PrologueSession) -> u32 {
        let mut lines = 0;
        while session.active_dialogue.is_some() {
            lines += 1;
            assert!(lines < 20, "conversation never ends");
            let last = session.base.hud.dialogue_option_keys.len() as u8;
            step(
                session,
                InputFrame {
                    dialogue_choice: Some(last),
                    ..Default::default()
                },
            );
        }
        lines
    }

    #[test]
    fn stage2_conversation_fills_the_hud_and_holds_the_player_still() {
        let mut session = new_prologue(uc_core::HeroBackground::Courier);
        assert_eq!(
            session.base.hud.objective_key.as_deref(),
            Some("goal.s2.market")
        );
        assert!(walk_to(&mut session, Vec3::new(1.0, 0.0, 18.4), false));
        press_e(&mut session);
        let hud = &session.base.hud;
        assert!(hud.dialogue_active);
        assert_eq!(
            hud.dialogue_speaker_key.as_deref(),
            Some("npc.watchman.name")
        );
        assert_eq!(
            hud.dialogue_text_key.as_deref(),
            Some("dlg.watchman.greeting")
        );
        assert!((2..=4).contains(&hud.dialogue_option_keys.len()));

        let before = session.player_pos();
        for _ in 0..60 {
            step(
                &mut session,
                InputFrame {
                    move_axis: [1.0, 1.0],
                    sprint: true,
                    strike: true,
                    ..Default::default()
                },
            );
        }
        let drift = session.player_pos().distance(before);
        assert!(drift < 0.05, "drifted {drift} m while talking");
        assert!(talk_through(&mut session) >= 3);
        let hud = &session.base.hud;
        assert!(!hud.dialogue_active && hud.dialogue_text_key.is_none());
        assert!(hud.dialogue_option_keys.is_empty());
        // The siren interrupts the talk, and the Rift opens a moment later, not at once.
        wait(&mut session, 5);
        assert!(!session.base.world.rift_portals.values().any(|r| r.active));
        wait(&mut session, 240);
        assert!(session.base.world.rift_portals.values().all(|r| r.active));
    }

    #[test]
    fn stage2_running_past_everyone_still_reaches_the_ending() {
        let mut session = new_prologue(uc_core::HeroBackground::Scavenger);
        for goal in [
            Vec3::new(0.0, 0.0, 9.0),
            Vec3::new(3.4, 0.0, 1.0),
            Vec3::new(0.0, 0.0, -6.8),
            Vec3::new(0.0, 0.0, -25.5),
        ] {
            assert!(walk_to(&mut session, goal, true), "stopped before {goal:?}");
        }
        assert_eq!(
            session.base.hud.objective_key.as_deref(),
            Some("goal.s2.behind_line")
        );
        wait(&mut session, 420);
        assert!(session.base.world.monsters.values().all(|m| !m.alive));
        assert_eq!(
            session.base.monsters_killed, 0,
            "the Tailors' kills are not the player's"
        );
        assert_eq!(
            session.base.hud.objective_key.as_deref(),
            Some("goal.s2.captain")
        );

        // Straight past the captain too, and up to the closed seam.
        assert!(walk_to(&mut session, Vec3::new(-2.6, 0.0, -46.0), true));
        press_e(&mut session);
        talk_through(&mut session);
        wait(&mut session, 60 * 45);
        assert_eq!(
            session.base.outcome,
            uc_core::GameOutcome::Playing,
            "the ending waits for the player"
        );
        assert_eq!(
            session.base.hud.objective_key.as_deref(),
            Some("goal.s2.threshold")
        );
        press_e(&mut session);
        wait(&mut session, 60);
        assert_eq!(
            session.base.outcome,
            uc_core::GameOutcome::Playing,
            "no snap to victory"
        );
        wait(&mut session, 180);
        assert_eq!(session.base.outcome, uc_core::GameOutcome::Victory);
        assert!(session.director.projected_to_trial && session.director.abyss_snapshot_taken);
    }

    #[test]
    fn stage2_chase_can_be_lost_and_resumes_at_the_alley() {
        let mut session = new_prologue(uc_core::HeroBackground::Medic);
        assert!(walk_to(&mut session, Vec3::new(1.0, 0.0, 18.4), false));
        press_e(&mut session);
        talk_through(&mut session);
        for goal in [
            Vec3::new(3.4, 0.0, 1.0),
            Vec3::new(0.0, 0.0, -6.8),
            Vec3::new(0.0, 0.0, -8.4),
        ] {
            assert!(walk_to(&mut session, goal, true));
        }
        assert_eq!(
            session.base.hud.objective_key.as_deref(),
            Some("goal.s2.run")
        );
        // A second of warning before anything can hurt, then standing still is fatal.
        let health = session.base.hud.health_ratio;
        wait(&mut session, 60);
        assert_eq!(session.base.hud.health_ratio, health);
        wait(&mut session, 60 * 20);
        assert_eq!(session.base.outcome, uc_core::GameOutcome::Defeated);

        press_restart(&mut session);
        assert_eq!(session.base.outcome, uc_core::GameOutcome::Playing);
        assert!(session.player_pos().z < -4.0 && session.player_pos().z > -7.5);
        assert!(session.director.facts.has_flag("met_watchman"));
        assert_eq!(session.base.hud.health_ratio, 1.0);
        assert!(
            walk_to(&mut session, Vec3::new(0.0, 0.0, -25.5), true),
            "second try works"
        );

        // Restarting while alive starts the whole prologue over.
        press_restart(&mut session);
        assert!(!session.director.facts.has_flag("met_watchman"));
        assert!(session.player_pos().z > 15.0);
    }

    #[test]
    fn stage1_goals_teach_in_order_and_knowledge_survives_a_restart() {
        let path = repo_root().join("games/unquenched/worlds/stage1_proving_ground.ron");
        let spec = WorldSpec::load_ron(&path).expect("load stage1_proving_ground.ron");
        let mut session = uc_sim::Stage1Session::new(spec, RunSeed(5));
        let goal = |session: &mut uc_sim::Stage1Session| {
            session.step_tick(
                InputFrame::default(),
                &mut uc_audio::HeadlessAudioSink::new(),
            );
            session.hud.objective_key.clone().unwrap_or_default()
        };
        let learn = |session: &mut uc_sim::Stage1Session, kind| {
            session.notebook.entries.insert(
                kind,
                uc_ai::MonsterKnowledge {
                    observed_progress: 1.0,
                    senses_unlocked: true,
                    habits_unlocked: true,
                    weakness_unlocked: true,
                },
            );
        };
        assert_eq!(goal(&mut session), "goal.observe_drone");
        learn(&mut session, uc_core::MonsterKind::Drone);
        assert_eq!(goal(&mut session), "goal.throw_bell");

        let pid = session.player_id();
        session.world.transforms.get_mut(&pid).unwrap().position = Vec3::new(5.0, 0.0, -2.5);
        assert_eq!(goal(&mut session), "goal.observe_stalker");
        learn(&mut session, uc_core::MonsterKind::Stalker);
        assert_eq!(goal(&mut session), "goal.cut_rope");

        session.restart();
        assert_eq!(session.tick, 0);
        assert!(
            session
                .notebook
                .knows_weakness(uc_core::MonsterKind::Stalker)
        );
    }
}
