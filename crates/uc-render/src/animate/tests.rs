use super::*;
use uc_core::{MonsterIntel, MonsterKind, RiftCategory, WorldId};
use uc_core::{NpcRole, VisualEvent, VisualEventKind};
use uc_ecs::{MeshAssetRef, NameTag, NpcComponent, PrimitiveMesh};

fn world_with(mesh: &str) -> (World, EntityId) {
    let mut world = World::new(WorldId(1));
    let id = world.spawn(Transform3D::default());
    world.mesh_assets.insert(id, MeshAssetRef(mesh.into()));
    if matches!(mesh, "hero" | "lamplighter") {
        world.players.insert(id, PlayerState::default());
    } else if let Some(kind) = match mesh {
        "drone" => Some(MonsterKind::Drone),
        "stalker" => Some(MonsterKind::Stalker),
        _ => None,
    } {
        world.monsters.insert(
            id,
            MonsterState {
                kind,
                rift_power: RiftCategory::Wound,
                intel: MonsterIntel::Stalker,
                hp: 100.0,
                max_hp: 100.0,
                alert: AlertState::Calm,
                suspicion: 0.0,
                facing_yaw: 0.0,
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
    } else {
        world.npcs.insert(
            id,
            NpcComponent { role: NpcRole::Watchman, dialogue_id: String::new(), talked: false, activity: Activity::Free },
        );
    }
    (world, id)
}

fn walk(world: &mut World, id: EntityId, animator: &mut ActorAnimator, dt: f32, secs: f32, speed: f32) {
    for _ in 0..(secs / dt).round() as usize {
        world.transforms.get_mut(&id).unwrap().position.z -= speed * dt;
        animator.update(world, dt);
    }
}

/// World positions of the points that matter for ground contact, bone by bone.
fn points(world: &World, id: EntityId, animator: &ActorAnimator) -> Vec<Vec3> {
    points_by_bone(world, id, animator).into_values().flatten().collect()
}

fn points_by_bone(world: &World, id: EntityId, animator: &ActorAnimator) -> BTreeMap<usize, Vec<Vec3>> {
    let rig = character_rig(&world.mesh_assets[&id].0).unwrap();
    let tf = world.transforms[&id];
    let turn = Mat4::from_rotation_y(if rig.turned { PI } else { 0.0 });
    let mut out = BTreeMap::new();
    for bone in 0..b::COUNT {
        // Hidden parts are shrunk to nothing and touch no ground.
        let shown = |sub: &usize| animator.poses().part(id, *sub).transform_vector3(Vec3::ONE).length() > 1.0e-4;
        let Some(sub) = (0..rig.submesh_bones.len()).find(|s| rig.submesh_bones[*s] == bone && shown(s)) else {
            continue;
        };
        let m = Mat4::from_scale_rotation_translation(tf.scale, tf.rotation, tf.position)
            * animator.poses().part(id, sub)
            * turn;
        out.insert(bone, rig.hull[bone].iter().map(|p| m.transform_point3(*p)).collect());
    }
    out
}

fn widest_gap(a: &[Vec3], b: &[Vec3]) -> f32 {
    a.iter().zip(b).map(|(p, q)| p.distance(*q)).fold(0.0, f32::max)
}

#[test]
fn every_character_is_finite_and_stays_above_the_floor_at_any_frame_rate() {
    for mesh in EVERYBODY {
        for dt in [1.0 / 240.0, 1.0 / 60.0, 0.1] {
            for speed in [0.0, 1.7, 4.2] {
                let (mut world, id) = world_with(mesh);
                let mut animator = ActorAnimator::default();
                walk(&mut world, id, &mut animator, dt, 2.0, speed);
                let parts = &animator.poses().0[&id];
                assert_eq!(parts.len(), character_rig(mesh).unwrap().submesh_bones.len());
                assert!(parts.iter().all(|m| m.is_finite()), "{mesh}");
                let low = points(&world, id, &animator).iter().fold(f32::MAX, |a, p| a.min(p.y));
                assert!(low > -0.03, "{mesh} at {speed} m/s reaches {low}");
            }
        }
    }
}

#[test]
fn frame_rate_does_not_change_the_pose() {
    for (mesh, speed) in [("hero", 3.8), ("hero", 6.2), ("mother", 1.3), ("stalker", 4.35), ("drone", 1.7)] {
        let run = |hz: f32| {
            let (mut world, id) = world_with(mesh);
            let mut animator = ActorAnimator::default();
            walk(&mut world, id, &mut animator, 1.0 / hz, 1.5, speed);
            walk(&mut world, id, &mut animator, 1.0 / hz, 0.5, 0.0);
            points(&world, id, &animator)
        };
        let gap = widest_gap(&run(10.0), &run(240.0));
        assert!(gap < 0.08, "{mesh} at {speed} m/s: {gap}");
    }
}

#[test]
fn planted_feet_do_not_slide() {
    for (mesh, speed) in [("hero", 1.9), ("hero", 3.8), ("hero", 6.2), ("stalker", 1.5), ("old_man", 0.9), ("child", 1.0), ("drone", 1.7), ("big drone", 1.7)] {
        let (mut world, id) = world_with(mesh.trim_start_matches("big "));
        if mesh.starts_with("big") {
            world.transforms.get_mut(&id).unwrap().scale = Vec3::splat(1.4);
        }
        let mut animator = ActorAnimator::default();
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0, speed);
        let mut before = points(&world, id, &animator);
        let mut slide = 0.0;
        for _ in 0..60 {
            walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0 / 60.0, speed);
            let now = points(&world, id, &animator);
            let contact = before
                .iter()
                .zip(&now)
                .filter(|(p, q)| p.y < 0.01 && q.y < 0.01)
                .map(|(p, q)| (*p - *q).length())
                .fold(f32::MAX, f32::min);
            slide += if contact < f32::MAX { contact } else { 0.0 };
            before = now;
        }
        // The body travels `speed` metres in this second.
        assert!(slide < 0.12 * speed, "{mesh} slid {slide} m");
    }
}

#[test]
fn same_input_gives_the_same_pose() {
    let run = || {
        let (mut world, id) = world_with("stalker");
        let mut animator = ActorAnimator::default();
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0, 2.0);
        animator.poses().0.clone()
    };
    assert_eq!(run(), run());
}

#[test]
fn teleport_and_removal_forget_old_motion() {
    let (mut world, id) = world_with("hero");
    let mut animator = ActorAnimator::default();
    walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0, 6.0);
    world.transforms.get_mut(&id).unwrap().position = Vec3::new(40.0, 0.0, 40.0);
    animator.update(&world, 1.0 / 60.0);
    assert_eq!(animator.actors[&id].velocity, Vec3::ZERO);

    world.mesh_assets.remove(&id);
    animator.update(&world, 1.0 / 60.0);
    assert!(animator.actors.is_empty());
    assert_eq!(animator.poses().part(id, 0), Mat4::IDENTITY);
}

#[test]
fn killed_monster_collapses_and_is_gone_before_it_is_cleared() {
    for mesh in ["stalker", "drone"] {
        let (mut world, id) = world_with(mesh);
        let mut animator = ActorAnimator::default();
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 0.5, 0.0);
        let top = |world: &World, animator: &ActorAnimator| {
            points(world, id, animator).iter().fold(f32::MIN, |a, p| a.max(p.y))
        };
        let standing = top(&world, &animator);
        world.monsters.get_mut(&id).unwrap().alive = false;
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.7, 0.0);
        let lying = top(&world, &animator);
        assert!(lying < 0.9 * standing, "{mesh}: {lying} of {standing}");
        let low = points(&world, id, &animator).iter().fold(f32::MAX, |a, p| a.min(p.y));
        assert!(low.abs() < 0.03, "{mesh} rests at {low}");
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 0.75, 0.0);
        assert!(top(&world, &animator) < 0.05);
    }
}

#[test]
fn monsters_out_of_play_are_not_drawn_and_wake_afresh() {
    let (mut world, id) = world_with("stalker");
    let mut animator = ActorAnimator::default();
    world.monsters.get_mut(&id).unwrap().brain.dormant = true;
    world.transforms.get_mut(&id).unwrap().position.y = -20.0;
    animator.update(&world, 1.0 / 60.0);
    assert!(animator.actors.is_empty());
    assert_eq!(animator.poses().part(id, 0).transform_vector3(Vec3::ONE), Vec3::ZERO);

    world.monsters.get_mut(&id).unwrap().brain.dormant = false;
    world.transforms.get_mut(&id).unwrap().position = Vec3::new(3.0, 0.0, 3.0);
    animator.update(&world, 1.0 / 60.0);
    assert_eq!(animator.actors[&id].velocity, Vec3::ZERO);
    assert_eq!(animator.actors[&id].since_death, NEVER);
}

#[test]
fn blow_lands_when_the_windup_ends_at_any_frame_rate() {
    for (mesh, total) in [("drone", 0.45_f32), ("stalker", 0.65)] {
        for ticks_per_frame in [1, 2, 5] {
            let (mut world, id) = world_with(mesh);
            let mut animator = ActorAnimator::default();
            animator.update(&world, 1.0 / 60.0);
            let ticks = (total * 60.0).round() as i32;
            let mut raised = 0.0_f32;
            for tick in 1..=ticks {
                let brain = &mut world.monsters.get_mut(&id).unwrap().brain;
                brain.attack_windup_total = total;
                brain.attack_windup = total * (1.0 - tick as f32 / ticks as f32);
                if tick == ticks {
                    brain.attack_windup = 0.0;
                    brain.attack_recovery = ATTACK_RECOVERY_S;
                }
                if tick % ticks_per_frame == 0 || tick == ticks {
                    animator.update(&world, ticks_per_frame as f32 / 60.0);
                    let a = &animator.actors[&id];
                    raised = raised.max(a.raised);
                    assert_eq!(a.blow == 1.0, tick == ticks, "{mesh} tick {tick}");
                }
            }
            assert!(raised > 0.9, "{mesh}: {raised}");
        }
    }
}

#[test]
fn interrupted_swing_fades_without_landing() {
    let (mut world, id) = world_with("stalker");
    let mut animator = ActorAnimator::default();
    animator.update(&world, 1.0 / 60.0);
    let brain = &mut world.monsters.get_mut(&id).unwrap().brain;
    (brain.attack_windup, brain.attack_windup_total) = (0.2, 0.65);
    animator.update(&world, 1.0 / 60.0);
    world.monsters.get_mut(&id).unwrap().brain.attack_windup = 0.0;
    let mut last = animator.actors[&id].raised;
    for _ in 0..40 {
        animator.update(&world, 1.0 / 60.0);
        let a = &animator.actors[&id];
        assert!(a.raised < last && last - a.raised < 0.25 && a.blow < 0.1);
        last = a.raised;
    }
    assert!(last < 0.01);
}

#[test]
fn crouch_squash_of_the_entity_is_cancelled() {
    let (mut world, id) = world_with("hero");
    world.players.get_mut(&id).unwrap().crouching = true;
    world.transforms.get_mut(&id).unwrap().scale.y = 1.1 / 1.8;
    let mut animator = ActorAnimator::default();
    animator.update(&world, 1.0 / 60.0);
    let rig = character_rig("hero").unwrap();
    let head = rig.submesh_bones.iter().position(|&x| x == b::HEAD).unwrap();
    let tf = world.transforms[&id];
    let m = Mat4::from_scale(tf.scale) * animator.poses().part(id, head);
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        assert!((m.transform_vector3(axis).length() - 1.0).abs() < 1.0e-3);
    }
}

const EVERYBODY: [&str; 24] = [
    "hero", "lamplighter", "watchman", "tailor_captain", "tailor_heavy", "quarantine_medic", "city_guard",
    "market_woman", "tram_driver", "teenager", "old_man", "village_trader", "barista", "waiter", "waitress",
    "cafe_friend", "office_worker", "student_girl", "builder", "mother", "child", "jogger_old", "drone", "stalker",
];
const ACTIVITIES: [Activity; 12] = [
    Activity::Free, Activity::Sit, Activity::SitDrink, Activity::SitTalk, Activity::Serve, Activity::Chat,
    Activity::Sweep, Activity::Stare, Activity::Panic, Activity::Cower, Activity::Fight, Activity::Down,
];

fn set_act(world: &mut World, id: EntityId, act: Activity) {
    if let Some(n) = world.npcs.get_mut(&id) {
        n.activity = act;
    }
    if let Some(p) = world.players.get_mut(&id) {
        p.activity = act;
    }
}

fn lowest(p: &[Vec3]) -> f32 {
    p.iter().fold(f32::MAX, |a, p| a.min(p.y))
}

fn bone_at(world: &World, id: EntityId, animator: &ActorAnimator, bone: usize) -> Vec3 {
    let rig = character_rig(&world.mesh_assets[&id].0).unwrap();
    let sub = (0..rig.submesh_bones.len())
        .find(|s| rig.submesh_bones[*s] == bone && animator.poses().part(id, *s) != Mat4::from_scale(Vec3::ZERO))
        .unwrap();
    let turn = Mat4::from_rotation_y(if rig.turned { PI } else { 0.0 });
    let tf = world.transforms[&id];
    (Mat4::from_scale_rotation_translation(tf.scale, tf.rotation, tf.position) * animator.poses().part(id, sub) * turn)
        .transform_point3(rig.pivots[bone])
}

#[test]
fn every_activity_is_sound_for_everybody() {
    for mesh in EVERYBODY.into_iter().filter(|m| !matches!(*m, "drone" | "stalker")) {
        for act in ACTIVITIES {
            for dt in [1.0 / 144.0, 1.0 / 15.0] {
                let (mut world, id) = world_with(mesh);
                let mut animator = ActorAnimator::default();
                walk(&mut world, id, &mut animator, dt, 0.3, 0.0);
                set_act(&mut world, id, act);
                for _ in 0..5 {
                    walk(&mut world, id, &mut animator, dt, 0.7, if act == Activity::Panic { 4.6 } else { 0.0 });
                    assert!(animator.poses().0[&id].iter().all(|m| m.is_finite()), "{mesh} {act:?}");
                    let low = lowest(&points(&world, id, &animator));
                    assert!(low > -0.04, "{mesh} {act:?} reaches {low}");
                }
            }
        }
    }
}

#[test]
fn people_sit_on_the_chair_and_change_without_jumps() {
    for mesh in EVERYBODY.into_iter().filter(|m| !matches!(*m, "drone" | "stalker")) {
        let (mut world, id) = world_with(mesh);
        let mut animator = ActorAnimator::default();
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0, 0.0);
        let mut before = points_by_bone(&world, id, &animator);
        for act in [Activity::SitTalk, Activity::Sit, Activity::Stare, Activity::Chat, Activity::Cower, Activity::Free] {
            set_act(&mut world, id, act);
            for _ in 0..90 {
                animator.update(&world, 1.0 / 60.0);
                let now = points_by_bone(&world, id, &animator);
                for (bone, now) in &now {
                    // Things taken into the hand appear at once; bodies may not.
                    if let Some(before) = before.get(bone) {
                        let gap = widest_gap(before, now);
                        // The tip of a blade swings faster than any limb.
                        let limit = if b::PROP.contains(bone) { 0.25 } else { 0.17 };
                        assert!(gap < limit, "{mesh}: bone {bone} jumps {gap} m going to {act:?}");
                    }
                }
                before = now;
            }
            if acts::is_seat(act) {
                let hip = bone_at(&world, id, &animator, b::PELVIS).y;
                assert!((0.45..0.75).contains(&hip), "{mesh}: hips at {hip}");
            }
        }
    }
}

#[test]
fn gestures_are_sound_and_end() {
    use Gesture::*;
    let all = [OpenDoor, ShoulderDoor, PickUp, PourOil, Ignite, ThrowBell, LookBack, TurnKey, PushHeavy, HelpUp, Thank];
    for (mesh, list) in [("hero", &all[..]), ("mother", &[Thank][..]), ("drone", &[Scratch, Squeeze][..]), ("stalker", &[TearDoor][..])] {
        for &g in list {
            let (mut world, id) = world_with(mesh);
            let mut animator = ActorAnimator::default();
            walk(&mut world, id, &mut animator, 1.0 / 60.0, 0.5, 0.0);
            assert!(g.beat() <= g.length());
            animator.play(id, g);
            animator.update(&world, 1.0 / 60.0);
            assert_eq!(animator.actors[&id].mv.gesture.map(|x| x.0), Some(g));
            for _ in 0..(g.length() * 30.0) as usize {
                animator.update(&world, 1.0 / 30.0);
                assert!(animator.poses().0[&id].iter().all(|m| m.is_finite()));
                let low = lowest(&points(&world, id, &animator));
                assert!(low > -0.05, "{mesh} {g:?} reaches {low}");
            }
            animator.update(&world, 0.1);
            assert_eq!(animator.actors[&id].mv.gesture, None, "{g:?}");
        }
    }
}

#[test]
fn each_event_starts_one_action_and_old_ones_none() {
    let (mut world, id) = world_with("hero");
    let mut animator = ActorAnimator::default();
    let event = |seq, kind| VisualEvent { seq, kind, position: Vec3::NEG_Z, strength: 1.0 };
    let mut log = vec![event(7, VisualEventKind::Pour)];
    animator.hear(&world, &log);
    walk(&mut world, id, &mut animator, 1.0 / 60.0, 0.1, 0.0);
    assert_eq!(animator.actors[&id].mv.gesture, None, "from before the first look");
    log.push(event(8, VisualEventKind::BellThrown));
    animator.hear(&world, &log);
    animator.update(&world, 1.0 / 60.0);
    assert_eq!(animator.actors[&id].mv.gesture.map(|g| g.0), Some(Gesture::ThrowBell));
    for _ in 0..120 {
        animator.hear(&world, &log);
        animator.update(&world, 1.0 / 60.0);
    }
    assert_eq!(animator.actors[&id].mv.gesture, None, "heard twice");
}

#[test]
fn stride_phase_runs_once_per_step() {
    let (mut world, id) = world_with("hero");
    let mut animator = ActorAnimator::default();
    assert!(animator.player_step().is_none());
    walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0, 6.2);
    let (mut steps, mut last) = (0, animator.player_step().unwrap());
    for _ in 0..120 {
        walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.0 / 60.0, 6.2);
        let now = animator.player_step().unwrap();
        assert!((0.0..1.0).contains(&now.phase) && now.sprint == 1.0 && now.walk == 1.0);
        if now.phase < last.phase {
            assert_ne!(now.left, last.left);
            steps += 1;
        }
        last = now;
    }
    // A cycle of two steps is 0.55 + 0.46 * 6.2 = 3.4 m long.
    assert!((7..=8).contains(&steps), "{steps} steps in two seconds");
}

#[test]
fn unseen_and_distant_people_cost_nothing_or_little() {
    let mut world = World::new(WorldId(1));
    let spots = [Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, -50.0), Vec3::new(0.0, 0.0, 30.0), Vec3::new(0.0, 0.0, -90.0)];
    let ids = spots.map(|p| {
        let id = world.spawn(Transform3D::from_translation(p));
        world.mesh_assets.insert(id, MeshAssetRef("jogger_old".into()));
        id
    });
    let mut animator = ActorAnimator::default();
    animator.set_view(Vec3::Y * 1.6, Vec3::new(0.0, 1.6, -1.0), 55.0, 16.0 / 9.0);
    animator.update(&world, 1.0 / 60.0);
    let mut before = animator.poses().0.clone();
    let mut changes = [0; 4];
    for _ in 0..60 {
        animator.update(&world, 1.0 / 60.0);
        for (i, id) in ids.iter().enumerate() {
            changes[i] += (animator.poses().0[id] != before[id]) as i32;
        }
        before = animator.poses().0.clone();
    }
    assert!(changes[0] == 60 && (10..=20).contains(&changes[1]) && changes[2..] == [0, 0], "{changes:?}");
}

#[test]
fn neighbours_differ_and_acquaintances_are_recognised() {
    let mut world = World::new(WorldId(1));
    let mut add = |name: &str, mesh: &str, x: f32| {
        let id = world.spawn(Transform3D::from_translation(Vec3::X * x));
        world.mesh_assets.insert(id, MeshAssetRef(mesh.into()));
        world.names.insert(id, NameTag(name.into()));
        world.npcs.insert(
            id,
            NpcComponent { role: NpcRole::Watchman, dialogue_id: String::new(), talked: false, activity: Activity::Free },
        );
        id
    };
    let mut crowd = Vec::new();
    for mesh in ["student_girl", "mother", "office_worker", "market_woman", "old_man", "city_guard", "tailor_heavy"] {
        for i in 0..4 {
            crowd.push((mesh, add(&format!("cafe_{mesh}_{i}"), mesh, i as f32 * 2.0)));
        }
    }
    let stuck = add("stuck_van", "waiter", 0.0);
    let helped = add("helped_van", "waiter", 80.0);
    let mut animator = ActorAnimator::default();
    animator.update(&world, 1.0 / 60.0);
    for (i, (mesh, a)) in crowd.iter().enumerate() {
        for (_, z) in crowd[i + 1..].iter().filter(|(m, _)| m == mesh) {
            let (a, z) = (&animator.actors[a].looks, &animator.actors[z].looks);
            let gap = a.difference(z, character_rig(mesh).unwrap());
            assert!(gap > 0.45, "two alike: {mesh} {gap}");
        }
    }
    assert_eq!(animator.actors[&stuck].looks.tones, animator.actors[&helped].looks.tones);
    assert_eq!(animator.actors[&stuck].looks.height, animator.actors[&helped].looks.height);

    let mut again = ActorAnimator::default();
    again.update(&world, 1.0 / 60.0);
    for (_, id) in &crowd {
        assert_eq!(animator.actors[id].looks.tones, again.actors[id].looks.tones);
    }
}

/// The flight of stairs of the prologue: entities glide up a ramp, the steps are boxes.
#[test]
fn feet_stand_on_the_steps_of_a_stair_and_on_the_floor_above() {
    let (rise, run) = (2.9_f32, 4.4_f32);
    for mesh in ["hero", "mother", "child"] {
        let (mut world, id) = world_with(mesh);
        for i in 0..16 {
            let half = ((i as f32 + 1.0) * rise / 16.0 - 0.01) / 2.0;
            let step = world.spawn(Transform3D::from_translation(Vec3::new(0.0, half, -(i as f32 + 0.5) * run / 16.0)));
            world.names.insert(step, NameTag(format!("stairs_hall_{i}")));
            world.meshes.insert(step, PrimitiveMesh::Box { half_extents: Vec3::new(0.75, half, run / 32.0) });
        }
        let slab = world.spawn(Transform3D::from_translation(Vec3::new(0.0, rise + 0.01, -run - 5.0)));
        world.meshes.insert(slab, PrimitiveMesh::Box { half_extents: Vec3::new(2.0, 0.01, 5.0) });
        world.names.insert(slab, NameTag("room_floor_upper".into()));
        let floor = |z: f32| {
            if z > 0.0 {
                0.0
            } else if z < -run {
                rise + 0.02
            } else {
                ((-z / run * 16.0).floor() + 1.0).min(16.0) * rise / 16.0 - 0.01
            }
        };
        world.transforms.get_mut(&id).unwrap().position.z = 1.0;
        let mut animator = ActorAnimator::default();
        let (mut worst, mut reach) = (0.0_f32, f32::MAX);
        for k in 0..420 {
            let p = &mut world.transforms.get_mut(&id).unwrap().position;
            p.z -= 1.3 / 60.0;
            p.y = (-p.z / run).clamp(0.0, 1.0) * rise;
            animator.update(&world, 1.0 / 60.0);
            if k < 30 {
                continue;
            }
            let soles: Vec<Vec3> = [b::FOOT[0], b::FOOT[1]]
                .iter()
                .map(|f| {
                    let rig = character_rig(mesh).unwrap();
                    let at = bone_at(&world, id, &animator, *f);
                    // The sole under the ankle.
                    at - Vec3::Y * rig.pivots[*f].y * animator.actors[&id].looks.height
                })
                .collect();
            for s in &soles {
                // Half a foot may hang over the edge of a step.
                worst = worst.max(floor(s.z + 0.15) - s.y);
            }
            // At least one foot is down, or nearly so.
            let gap = |s: &Vec3| [-0.15, 0.0, 0.15].map(|z| (s.y - floor(s.z + z)).abs()).into_iter().fold(f32::MAX, f32::min);
            reach = soles.iter().map(gap).fold(f32::MAX, f32::min);
            assert!(reach < 0.12, "{mesh} floats {reach} m at frame {k}");
        }
        assert!(worst < 0.08, "{mesh} sinks {worst} m into a step");
        let y = bone_at(&world, id, &animator, b::HEAD).y;
        assert!(y > rise + 0.85, "{mesh} stands upstairs, head at {y}, last reach {reach}");
    }
}

#[test]
fn bodies_lie_on_the_upper_floor() {
    let (mut world, id) = world_with("drone");
    world.transforms.get_mut(&id).unwrap().position.y = 2.9;
    let slab = world.spawn(Transform3D::from_translation(Vec3::Y * 2.91));
    world.meshes.insert(slab, PrimitiveMesh::Box { half_extents: Vec3::new(4.0, 0.01, 4.0) });
    let mut animator = ActorAnimator::default();
    walk(&mut world, id, &mut animator, 1.0 / 60.0, 0.5, 0.0);
    assert!((lowest(&points(&world, id, &animator)) - 2.92).abs() < 0.03);
    world.monsters.get_mut(&id).unwrap().alive = false;
    walk(&mut world, id, &mut animator, 1.0 / 60.0, 1.6, 0.0);
    assert!((lowest(&points(&world, id, &animator)) - 2.92).abs() < 0.03);
}
