//! Checks of the guided prologue: the level, its texts, every step on its own, and whole runs by
//! bots that play under the same rules as a person.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use uc_audio::HeadlessAudioSink;
use uc_core::{GameOutcome, HeroBackground, RunSeed, Vec3};
use uc_ecs::InputFrame;
use uc_narrative::DialogueBundle;
use uc_sim::{GuidedReport, Pace, PrologueSession, run_guided_bot, run_guided_bot_from};
use uc_world::{TaskDone, WorldSpec, WorldValidator};

const BACKGROUNDS: [HeroBackground; 3] = [
    HeroBackground::Scavenger,
    HeroBackground::Medic,
    HeroBackground::Courier,
];

fn data(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../games/unquenched")
        .join(path)
}

fn level() -> WorldSpec {
    WorldSpec::load_ron(&data("worlds/stage2_last_shift.ron")).expect("last shift")
}

fn dialogue() -> DialogueBundle {
    DialogueBundle::load_for_prologue(&data("data/dialogue/prologue_edgewall.ron"))
        .expect("prologue dialogue")
}

fn texts(language: &str) -> BTreeMap<String, String> {
    let raw = std::fs::read_to_string(data(&format!("locale/{language}.json"))).unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn session() -> PrologueSession {
    PrologueSession::new(level(), dialogue(), HeroBackground::Scavenger, RunSeed(42))
}

fn play(background: HeroBackground, pace: Pace, from: usize) -> GuidedReport {
    play_in("en", background, pace, from)
}

fn play_in(language: &str, background: HeroBackground, pace: Pace, from: usize) -> GuidedReport {
    let text = texts(language);
    let words = |key: &str| text.get(key).map_or(0, |t| t.split_whitespace().count());
    let (spec, dlg) = (level(), dialogue());
    run_guided_bot_from(
        &spec,
        &dlg,
        background,
        RunSeed(42),
        110_000,
        pace,
        &words,
        from,
    )
}

fn tick(s: &mut PrologueSession, input: InputFrame) {
    s.step_tick(input, &mut HeadlessAudioSink::new());
}

fn skip() -> InputFrame {
    InputFrame {
        skip_scene: true,
        ..InputFrame::default()
    }
}

#[test]
fn level_is_valid_and_no_building_stands_in_a_room() {
    let spec = level();
    let report = WorldValidator::validate(&spec);
    assert!(report.valid, "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    let named = |start: &'static str| {
        spec.static_boxes
            .iter()
            .filter(move |b| b.name.starts_with(start))
    };
    assert!(named("block_").count() > 0 && named("room_floor_").count() > 0);
    for block in named("block_") {
        for room in named("room_floor_") {
            let gap = (block.center - room.center).abs() - block.half_extents - room.half_extents;
            // Only the height people move in counts: a house may stand under or over a room.
            let floor = room.center.y;
            let (low, high) = (
                block.center.y - block.half_extents.y,
                block.center.y + block.half_extents.y,
            );
            let clear = high <= floor + 0.01 || low >= floor + 2.4;
            let apart = clear || gap.x > -0.01 || gap.z > -0.01;
            assert!(apart, "{} reaches into {}", block.name, room.name);
        }
    }
}

#[test]
fn every_text_of_the_story_exists_in_both_languages() {
    let spec = level();
    let mut keys = BTreeSet::new();
    for task in spec.story.iter().flat_map(|s| &s.tasks) {
        keys.insert(task.goal_key.clone());
        keys.extend(task.hints.iter().cloned());
        keys.extend(task.keys.iter().cloned());
        keys.extend(task.say.clone());
        if !task.keys.is_empty() {
            keys.insert(format!("tutorial.{}.title", task.id));
            keys.insert(format!("tutorial.{}.body", task.id));
        }
    }
    for shot in spec.story.iter().flat_map(|s| &s.scene) {
        keys.extend(shot.say.clone());
    }
    for f in &spec.fixtures {
        keys.insert(f.prompt.clone());
        keys.extend(f.missing.clone());
        keys.extend(f.text.clone());
    }
    for page in &spec.inspectables {
        keys.extend(page.note.iter().cloned());
    }
    for door in &spec.doors {
        keys.extend(door.locked.clone());
    }
    for language in ["en", "uk"] {
        let have = texts(language);
        let missing: Vec<_> = keys.iter().filter(|k| !have.contains_key(*k)).collect();
        assert!(missing.is_empty(), "{language}: {missing:?}");
    }
}

#[test]
fn story_refers_only_to_things_that_exist() {
    let spec = level();
    let boxes: BTreeSet<_> = spec.static_boxes.iter().map(|b| b.name.as_str()).collect();
    for f in &spec.fixtures {
        for name in f.takes.iter().chain(f.moves.iter().map(|m| &m.0)) {
            assert!(boxes.contains(name.as_str()), "{} uses {name}", f.name);
        }
        let opens = f
            .opens
            .iter()
            .all(|d| spec.doors.iter().any(|x| &x.name == d));
        assert!(opens, "{} opens a missing door", f.name);
    }
    for step in &spec.story {
        let places = step
            .place
            .iter()
            .chain(step.tasks.iter().filter_map(|t| t.place.as_ref()));
        for place in places {
            assert!(spec.markers(place).next().is_some(), "{}: {place}", step.id);
        }
        for task in &step.tasks {
            if let TaskDone::Reach(area) = &task.done {
                assert!(spec.areas.iter().any(|a| &a.id == area), "{area}");
            }
        }
    }
}

#[test]
fn prologue_can_be_finished_from_every_step() {
    for step in 0..level().story.len() {
        let mut s = session();
        s.jump_to_step(step);
        assert_eq!(s.story_position().unwrap().0, step);
        let r = play(HeroBackground::Scavenger, Pace::Skipper, step);
        assert!(r.run.victory, "from step {step}: {:?}", r.tasks);
    }
}

#[test]
fn level_can_start_at_a_step_and_restarts_normally() {
    let mut spec = level();
    spec.start_step = 7;
    let mut s = PrologueSession::new(spec, dialogue(), HeroBackground::Medic, RunSeed(42));
    assert_eq!(s.story_position().unwrap().0, 7);
    s.restart();
    assert_eq!(s.story_position().unwrap().0, 0);
}

#[test]
fn all_backgrounds_finish_skipping_and_hurrying() {
    for background in BACKGROUNDS {
        for pace in [Pace::Skipper, Pace::Fast] {
            let r = play(background, pace, 0);
            assert!(r.run.victory, "{background:?} {pace:?}: {:?}", r.tasks);
        }
    }
}

#[test]
fn first_time_player_needs_about_a_quarter_of_an_hour_and_gets_hurt() {
    for (background, language) in BACKGROUNDS.into_iter().flat_map(|b| [(b, "en"), (b, "uk")]) {
        let r = play_in(language, background, Pace::FirstTime, 0);
        assert!(r.run.victory, "{background:?}: {:?}", r.tasks);
        let minutes = r.run.ticks as f32 / 3600.0;
        // Ukrainian says the same in fewer, longer words, so counting words gives less there.
        let least = if language == "en" { 14.0 } else { 11.0 };
        assert!(
            (least..=17.0).contains(&minutes),
            "{background:?} {language}: {minutes}"
        );
        assert!(r.longest_without_checkpoint_s <= 90.0, "{r:?}");
        assert!(r.lowest_health < 0.9, "nothing ever hurt {background:?}");
        assert!(r.run.attempts <= 3, "{background:?}: {:?}", r.deaths);
    }
}

#[test]
fn careless_player_is_caught_in_the_yard_the_laundry_and_the_chase() {
    for (step, part) in [(6, "C"), (7, "E"), (10, "G")] {
        let r = play(HeroBackground::Scavenger, Pace::Careless, step);
        assert!(r.deaths.contains_key(part), "step {step}: {:?}", r.deaths);
    }
}

#[test]
fn losing_near_the_end_of_the_chase_does_not_block_the_captain() {
    let r = play(HeroBackground::Scavenger, Pace::Careless, 10);
    assert!(r.run.attempts > 1 && r.run.victory, "{:?}", r.tasks);
}

#[test]
fn holding_skip_ends_a_scene_and_a_tap_does_not() {
    let mut s = session();
    while !s.scene_playing() {
        tick(&mut s, InputFrame::default());
    }
    for _ in 0..20 {
        tick(&mut s, skip());
    }
    assert!(s.scene_playing());
    assert!(s.base.hud.skip_progress > 0.0);
    tick(&mut s, InputFrame::default());
    for _ in 0..30 {
        tick(&mut s, skip());
    }
    assert!(s.scene_playing(), "a released key must start again");
    for _ in 0..12 {
        tick(&mut s, skip());
    }
    assert!(!s.scene_playing());
}

#[test]
fn same_inputs_give_the_same_run_with_scenes_and_slow_time() {
    let run = || {
        let mut s = session();
        s.jump_to_step(5);
        let (mut slowest, mut hashes) = (1.0_f32, Vec::new());
        for i in 0..900_u32 {
            let input = InputFrame {
                move_axis: [0.0, if i > 200 { -1.0 } else { 0.0 }],
                sprint: i > 200,
                look_delta: [if i % 7 == 0 { 0.01 } else { 0.0 }, 0.0],
                interact: i % 40 == 0,
                ..InputFrame::default()
            };
            tick(&mut s, input);
            slowest = slowest.min(s.base.hud.time_scale);
            hashes.push(s.state_hash());
        }
        (slowest, hashes)
    };
    let (first, second) = (run(), run());
    assert!(first.0 < 0.9, "no slow time in this stretch");
    assert_eq!(first, second);

    let en = texts("en");
    let words = |key: &str| en.get(key).map_or(0, |t| t.len() / 6);
    let whole = || {
        let (spec, dlg) = (level(), dialogue());
        let b = HeroBackground::Courier;
        run_guided_bot(&spec, &dlg, b, RunSeed(7), 110_000, Pace::Fast, &words)
    };
    assert_eq!(whole(), whole());
}

#[test]
fn death_restarts_at_the_last_checkpoint_with_everything_done_before() {
    let mut s = session();
    s.jump_to_step(7);
    s.base.loot.cores_absorbed = 3;
    for rift in s.base.world.rift_portals.values_mut() {
        rift.escalation_timer = 20.0;
    }
    s.save_retry_here();
    let done = |s: &PrologueSession| s.director.facts.has_flag("used_four_key");
    let (place, known) = (s.retry_position(), done(&s));
    let pid = s.player_id();
    let mut left = 60 * 120;
    while s.base.outcome != GameOutcome::Defeated {
        // Out of the building there is nothing to be safe from; the test takes the health.
        s.base.world.players.get_mut(&pid).unwrap().health = 0.0;
        tick(&mut s, InputFrame::default());
        s.base.outcome = GameOutcome::Defeated;
        left -= 1;
        assert!(left > 0);
    }
    s.restart();
    assert_eq!(s.base.outcome, GameOutcome::Playing);
    assert_eq!(s.retry_position(), place);
    assert_eq!(done(&s), known);
    assert_eq!(s.base.loot.cores_absorbed, 3);
    assert!(s.base.world.rift_portals.values().any(|r| r.escalation_timer >= 20.0));
    assert!(s.base.world.players[&s.player_id()].health > 50.0);
}

#[test]
fn at_most_two_of_the_pack_strike_at_once() {
    for step in [6, 8] {
        let mut s = session();
        s.jump_to_step(step);
        for _ in 0..60 * 30 {
            let input = if s.scene_playing() {
                skip()
            } else {
                InputFrame::default()
            };
            tick(&mut s, input);
            let world = &s.base.world;
            let here = |id| world.transforms[id].position.y > -5.0;
            let swinging = (world.monsters.iter())
                .filter(|(id, m)| m.alive && here(id) && m.brain.attack_windup > 0.0)
                .count();
            assert!(swinging <= 2, "{swinging} at once in step {step}");
        }
    }
}

#[test]
fn pack_is_small_and_the_first_one_tiny() {
    let spec = level();
    let scale = |start: &str| -> Vec<f32> {
        let some = spec.monsters.iter().filter(|m| m.name.starts_with(start));
        some.map(|m| m.scale).collect()
    };
    assert_eq!(scale("tiny_"), [0.45]);
    let pack = scale("pack_");
    assert!(
        pack.len() >= 3 && pack.iter().all(|s| (0.6..=0.9).contains(s)),
        "{pack:?}"
    );
}

#[test]
fn heavy_things_need_several_shoves() {
    let mut s = session();
    s.jump_to_step(10);
    let door = s
        .base
        .spec
        .fixtures
        .iter()
        .find(|f| f.name == "tram_door")
        .unwrap()
        .clone();
    assert!(door.heavy > 0);
    while s.scene_playing() {
        tick(&mut s, skip());
    }
    let pid = s.player_id();
    let at = door.position + Vec3::new(0.0, 0.1, 0.2);
    let mut presses = 0;
    while !s.director.facts.has_flag("tram_open") {
        s.base.world.transforms.get_mut(&pid).unwrap().position = at;
        let interact = s.base.tick.is_multiple_of(40);
        presses += u32::from(interact);
        tick(
            &mut s,
            InputFrame {
                interact,
                ..InputFrame::default()
            },
        );
        assert!(presses < 20);
    }
    assert!(presses > door.heavy);
}
