//! Checks of the generated city: the file is up to date, everything can be reached, nobody can
//! leave the map, and the prologue finishes however the player gets there.

use std::path::PathBuf;

use uc_audio::HeadlessAudioSink;
use uc_core::{AlertState, GameOutcome, HeroBackground, MonsterKind, PrologueBeat, RunSeed, Vec3};
use uc_ecs::InputFrame;
use uc_narrative::DialogueBundle;
use uc_nav::NavAgentProfile::{Human, Stalker};
use uc_sim::{BotRoute, PrologueSession, Stage1Session, run_prologue_bot, run_prologue_bot_via};
use uc_world::{WorldSpec, WorldValidator, city};

fn data(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../games/unquenched")
        .join(path)
}

fn city_world() -> WorldSpec {
    WorldSpec::load_ron(&data("worlds/stage2_edgewall_city.ron")).expect("city world")
}

fn dialogue() -> DialogueBundle {
    DialogueBundle::load_for_prologue(&data("data/dialogue/prologue_edgewall.ron"))
        .expect("prologue dialogue")
}

const VILLAGES: [(&str, Vec3); 4] = [
    ("bellfolk", Vec3::new(-320.0, 0.0, 7.0)),
    ("hush", Vec3::new(320.0, 0.0, 7.0)),
    ("embankment", Vec3::new(-320.0, 0.0, -152.0)),
    ("ashfield", Vec3::new(-73.0, 0.0, 320.0)),
];

/// Cells a person can walk to from the spawn point, on a one-meter grid.
fn walkable(session: &Stage1Session) -> std::collections::BTreeSet<(i32, i32)> {
    let at = |(x, z): (i32, i32)| Vec3::new(x as f32 + 0.25, 0.0, z as f32 + 0.25);
    let spawn = session.spec.player_spawn;
    let mut seen = std::collections::BTreeSet::from([(spawn.x as i32, spawn.z as i32)]);
    let mut todo: Vec<(i32, i32)> = seen.iter().copied().collect();
    while let Some((x, z)) = todo.pop() {
        for next in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
            let half = (at((x, z)) + at(next)) / 2.0;
            if !session.nav.is_blocked(at(next), Human)
                && !session.nav.is_blocked(half, Human)
                && seen.insert(next)
            {
                todo.push(next);
            }
        }
    }
    seen
}

#[test]
fn city_file_matches_its_plan() {
    let plan_file = "games/unquenched/data/city/edgewall_plan.ron";
    let plan = city::CityPlan::load_ron(&data("data/city/edgewall_plan.ron")).expect("plan");
    let text = city::world_to_ron(&city::build_city(&plan), plan_file).expect("world text");
    let on_disk = std::fs::read_to_string(data("worlds/stage2_edgewall_city.ron")).unwrap();
    assert!(
        text.replace("\r\n", "\n") == on_disk.replace("\r\n", "\n"),
        "the city file is out of date: run `uniquecore build-city {plan_file}`"
    );
}

#[test]
fn city_is_valid_open_everywhere_and_closed_at_the_edge() {
    let spec = city_world();
    let report = WorldValidator::validate(&spec);
    assert!(report.valid && report.warnings.is_empty(), "{report:?}");
    let session = PrologueSession::new(spec, dialogue(), HeroBackground::Medic, RunSeed(1));
    let reach = walkable(&session.base);
    let near = |p: Vec3, r: i32| {
        (-r..=r).any(|dx| (-r..=r).any(|dz| reach.contains(&(p.x as i32 + dx, p.z as i32 + dz))))
    };
    let spec = &session.base.spec;

    // Every village, and everything there is to look at or talk to outside the checkpoint.
    for (name, at) in VILLAGES {
        assert!(near(at, 1), "{name} cannot be reached");
    }
    let checkpoint = |p: Vec3| spec.in_area("tailors_line", p);
    for i in &spec.inspectables {
        assert!(checkpoint(i.position) || near(i.position, 1), "{}", i.name);
    }
    for n in &spec.npcs {
        assert!(checkpoint(n.position) || near(n.position, 1), "{}", n.name);
    }
    // The checkpoint is shut until the siren, and no one walks off the map or into the river.
    assert!(
        !reach
            .iter()
            .any(|&(x, z)| checkpoint(Vec3::new(x as f32, 0.0, z as f32)))
    );
    let bridges = [(-73.0, 5.0), (110.0, 3.5), (-258.0, 4.0), (258.0, 4.0)];
    for &(x, z) in &reach {
        let (x, z) = (x as f32 + 0.25, z as f32 + 0.25);
        assert!(
            (-375.0..=375.0).contains(&x) && (-210.0..=375.0).contains(&z),
            "leak at {x},{z}"
        );
        if (107.0..129.0).contains(&z) {
            assert!(
                bridges.iter().any(|(b, half)| (x - b).abs() <= *half),
                "in the river at {x}"
            );
        }
    }
    // Where people do walk is most of the open ground: no big sealed-off yards.
    let mut sealed = 0;
    for x in -209..209 {
        for z in (-209..100).chain(140..209) {
            let p = Vec3::new(x as f32 + 0.25, 0.0, z as f32 + 0.25);
            if !session.base.nav.is_blocked(p, Human) && !checkpoint(p) && !reach.contains(&(x, z))
            {
                sealed += 1;
            }
        }
    }
    assert!(sealed < 400, "{sealed} m2 of open ground cannot be reached");
}

#[test]
fn stalker_can_follow_both_chase_routes() {
    let session = Stage1Session::new(city_world(), RunSeed(1));
    for route in ["route_main", "route_other"] {
        let stops: Vec<Vec3> = session.spec.markers(route).collect();
        for pair in stops.windows(2) {
            // The Tailors open their gates at the siren; this session has not heard it.
            if session.spec.in_area("tailors_line", pair[1]) {
                continue;
            }
            let path = session.nav.find_path(pair[0], pair[1], Stalker);
            assert!(path.is_some(), "{route}: stuck at {:?}", pair[0]);
        }
    }
}

#[test]
fn city_bot_finishes_with_every_background_on_both_routes() {
    let (spec, talk) = (city_world(), dialogue());
    for (bg, route) in [
        (HeroBackground::Scavenger, BotRoute::Main),
        (HeroBackground::Medic, BotRoute::Main),
        (HeroBackground::Courier, BotRoute::Main),
        (HeroBackground::Scavenger, BotRoute::Other),
        (HeroBackground::Medic, BotRoute::Other),
        (HeroBackground::Courier, BotRoute::Other),
    ] {
        let run = run_prologue_bot_via(&spec, &talk, bg, RunSeed(42), 14_400, route);
        assert!(
            run.victory && run.projected_to_trial,
            "{bg:?} {route:?}: {run:?}"
        );
    }
    let one = run_prologue_bot(&spec, &talk, HeroBackground::Medic, RunSeed(7), 14_400);
    let two = run_prologue_bot(&spec, &talk, HeroBackground::Medic, RunSeed(7), 14_400);
    assert_eq!(one.final_hash, two.final_hash);
}

#[test]
fn siren_outside_the_wall_lets_the_player_back_in() {
    let mut spec = city_world();
    spec.calm_limit_s = Some(5.0);
    let talk = dialogue();
    for (name, at) in VILLAGES {
        let mut spec = spec.clone();
        spec.player_spawn = at;
        let run = run_prologue_bot(&spec, &talk, HeroBackground::Courier, RunSeed(3), 18_000);
        assert!(run.victory, "from {name}: {run:?}");
    }
}

#[test]
fn gates_shut_behind_the_player_and_stay_shut() {
    let mut spec = city_world();
    spec.calm_limit_s = Some(0.5);
    let gate = spec
        .siren_gates
        .iter()
        .find(|g| g.name == "gate_west")
        .unwrap()
        .clone();
    let mut audio = HeadlessAudioSink::new();

    // Outside: every gate waits.
    spec.player_spawn = Vec3::new(-230.0, 0.0, 7.0);
    let mut out = PrologueSession::new(spec.clone(), dialogue(), HeroBackground::Medic, RunSeed(1));
    for _ in 0..120 {
        out.step_tick(InputFrame::default(), &mut audio);
    }
    assert_eq!(out.director.beat, PrologueBeat::RiftOpens);
    assert!(!out.base.nav.is_blocked(gate.center, Human));
    assert_eq!(
        out.base.hud.objective_key.as_deref(),
        Some("goal.s2.get_inside")
    );

    // Inside: they fall at once.
    spec.player_spawn = Vec3::new(-190.0, 0.0, 7.0);
    let mut inside = PrologueSession::new(spec, dialogue(), HeroBackground::Medic, RunSeed(1));
    for _ in 0..120 {
        inside.step_tick(InputFrame::default(), &mut audio);
    }
    assert!(inside.base.nav.is_blocked(gate.center, Human));
    let west = Vec3::new(-230.0, 0.0, 7.0);
    let way_out = inside.base.nav.find_path(inside.player_pos(), west, Human);
    assert!(way_out.is_none(), "there is a hole in the Wall");
    // The checkpoint opened at the same moment.
    let captain = Vec3::new(-10.0, 0.0, -144.0);
    assert!(
        inside
            .base
            .nav
            .find_path(inside.player_pos(), captain, Human)
            .is_some()
    );
    assert_eq!(inside.base.outcome, GameOutcome::Playing);
}

#[test]
fn townsfolk_speak_both_languages_and_every_talk_ends() {
    let talk = dialogue();
    talk.validate().expect("valid dialogue");
    let locale = |name: &str| -> std::collections::BTreeMap<String, String> {
        serde_json::from_str(&std::fs::read_to_string(data(name)).unwrap()).unwrap()
    };
    let (en, uk) = (locale("locale/en.json"), locale("locale/uk.json"));
    let spec = city_world();
    let keys = talk.collect_locale_keys();
    let looks = spec.inspectables.iter().map(|i| i.text_key.clone());
    let places = spec.zones.iter().map(|z| format!("district.{}", z.id.0));
    for key in keys.into_iter().chain(looks).chain(places) {
        assert!(
            en.contains_key(&key) && uk.contains_key(&key),
            "no text for {key}"
        );
    }
    for npc in &spec.npcs {
        assert!(
            talk.trees.contains_key(&npc.dialogue_id),
            "{} is mute",
            npc.name
        );
    }
}

/// A session at the mouth of the lanes, with the siren over and the chase just begun.
fn chase() -> PrologueSession {
    let mut spec = city_world();
    spec.calm_limit_s = Some(0.1);
    spec.player_spawn = Vec3::new(-27.5, 0.0, -84.0);
    let mut session = PrologueSession::new(spec, dialogue(), HeroBackground::Medic, RunSeed(5));
    let mut audio = HeadlessAudioSink::new();
    for _ in 0..600 {
        let forward = InputFrame {
            move_axis: [0.0, 1.0],
            ..Default::default()
        };
        session.step_tick(forward, &mut audio);
        if session.director.beat == PrologueBeat::StalkerChase {
            return session;
        }
    }
    panic!("the chase never began");
}

fn stalker(session: &PrologueSession) -> (AlertState, Vec3) {
    let world = &session.base.world;
    let mut all = world.monsters.iter();
    let (id, m) = all.find(|(_, m)| m.kind == MonsterKind::Stalker).unwrap();
    (m.alert, world.transforms[id].position)
}

#[test]
fn standing_still_in_the_chase_gets_you_caught() {
    let mut session = chase();
    let mut audio = HeadlessAudioSink::new();
    for _ in 0..60 * 30 {
        session.step_tick(InputFrame::default(), &mut audio);
    }
    assert_eq!(session.base.outcome, GameOutcome::Defeated);
}

#[test]
fn hiding_out_of_sight_shakes_the_stalker_off() {
    let mut session = chase();
    let mut audio = HeadlessAudioSink::new();
    // Behind the bins in a Panelki yard, well out of sight.
    let pid = session.player_id();
    session
        .base
        .world
        .transforms
        .get_mut(&pid)
        .unwrap()
        .position = Vec3::new(-122.0, 0.0, -72.0);
    let crouched = InputFrame {
        crouch: true,
        ..Default::default()
    };
    let mut calm = 0;
    for _ in 0..60 * 30 {
        session.step_tick(crouched, &mut audio);
        calm += u32::from(stalker(&session).0 != AlertState::Chasing);
    }
    assert_eq!(session.base.outcome, GameOutcome::Playing);
    assert!(
        calm > 60 * 20,
        "it chased a hidden player for {} ticks",
        1800 - calm
    );
}
