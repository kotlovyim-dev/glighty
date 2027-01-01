//! Renders contact sheets of the procedural characters: turnarounds, walk cycles and actions.
//!
//! `cargo run -p uc-render --example pose_sheet -- <out_dir> [filter]`
//!
//! Poses come from the real `ActorAnimator`. They are baked into static meshes so that many
//! moments fit into one picture.

use std::collections::BTreeMap;
use std::path::PathBuf;

use uc_anim::{MeshAsset, ProceduralMeshLibrary};
use uc_core::{Activity, AlertState, EntityId, MonsterIntel, MonsterKind, NpcRole, Quat, RiftCategory, Vec3, WorldId};
use uc_ecs::{
    MeshAssetRef, MonsterState, NpcComponent, PlayerState, PointLight, PrimitiveMesh, SurfaceStyle, Transform3D,
    Velocity, World,
};
use uc_render::{ActorAnimator, Gesture, HeadlessRenderer, RenderFlags};
use uc_world::CameraBookmark;

const NAMES: [&str; 24] = [
    "hero",
    "watchman",
    "tailor_captain",
    "tailor_heavy",
    "quarantine_medic",
    "drone",
    "stalker",
    "lamplighter",
    "city_guard",
    "market_woman",
    "tram_driver",
    "teenager",
    "old_man",
    "village_trader",
    "barista",
    "waiter",
    "waitress",
    "cafe_friend",
    "office_worker",
    "student_girl",
    "builder",
    "mother",
    "child",
    "jogger_old",
];

/// World with one live character (and, for monsters and NPCs, a player to react to).
struct Stage {
    world: World,
    actor: EntityId,
    name: &'static str,
    animator: ActorAnimator,
}

impl Stage {
    fn new(name: &'static str) -> Self {
        let mut world = World::new(WorldId(1));
        let actor = world.spawn(Transform3D::default());
        world.mesh_assets.insert(actor, MeshAssetRef(name.into()));
        world.velocities.insert(actor, Velocity::default());
        match name {
            "hero" | "lamplighter" => {
                world.players.insert(actor, PlayerState::default());
            }
            "drone" | "stalker" => {
                let kind = if name == "drone" { MonsterKind::Drone } else { MonsterKind::Stalker };
                world.monsters.insert(
                    actor,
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
            }
            _ => {
                world.npcs.insert(
                    actor,
                    NpcComponent {
                        role: NpcRole::Watchman,
                        dialogue_id: String::new(),
                        talked: false, activity: Default::default()
                    },
                );
            }
        }
        Self {
            world,
            actor,
            name,
            animator: ActorAnimator::default(),
        }
    }

    fn with_player(mut self, at: Vec3) -> Self {
        let id = self.world.spawn(Transform3D::from_translation(at));
        self.world.players.insert(id, PlayerState::default());
        self
    }

    /// Advances one frame, moving in the actor's own frame (`x` right, `z` forward for `-Z` models).
    fn step(&mut self, dt: f32, velocity: Vec3) {
        if let Some(tf) = self.world.transforms.get_mut(&self.actor) {
            tf.position += tf.rotation * velocity * dt;
        }
        self.world.velocities.insert(self.actor, Velocity(velocity));
        self.animator.update(&self.world, dt);
    }

    fn run(&mut self, secs: f32, velocity: Vec3) {
        let n = (secs * 60.0).round().max(1.0) as usize;
        for _ in 0..n {
            self.step(1.0 / 60.0, velocity);
        }
    }

    /// Like `new`, but as another individual: looks depend on the entity number.
    fn person(name: &'static str, number: usize) -> Self {
        let mut stage = Self::new(name);
        for _ in 0..number {
            stage.world.spawn(Transform3D::default());
        }
        let id = stage.world.spawn(Transform3D::default());
        let old = std::mem::replace(&mut stage.actor, id);
        stage.world.mesh_assets.remove(&old);
        stage.world.mesh_assets.insert(id, MeshAssetRef(name.into()));
        if let Some(n) = stage.world.npcs.remove(&old) {
            stage.world.npcs.insert(id, n);
        }
        if let Some(m) = stage.world.monsters.remove(&old) {
            stage.world.monsters.insert(id, m);
        }
        if let Some(p) = stage.world.players.remove(&old) {
            stage.world.players.insert(id, p);
        }
        stage
    }

    fn act(&mut self, a: Activity) {
        if let Some(n) = self.world.npcs.get_mut(&self.actor) {
            n.activity = a;
        }
        if let Some(p) = self.world.players.get_mut(&self.actor) {
            p.activity = a;
        }
    }

    /// Yaw that turns it towards the camera.
    fn front(&self) -> f32 {
        std::f32::consts::PI
    }

    fn monster(&mut self) -> &mut MonsterState {
        self.world.monsters.get_mut(&self.actor).expect("monster stage")
    }

    fn player(&mut self) -> &mut PlayerState {
        self.world.players.get_mut(&self.actor).expect("hero stage")
    }

    /// Current pose as a static mesh, including the entity scale.
    fn bake(&self, lib: &BTreeMap<String, MeshAsset>) -> MeshAsset {
        let mut mesh = lib[self.name].clone();
        let tf = self.world.transforms[&self.actor];
        let mut tints = Vec::new();
        for (i, sub) in mesh.submeshes.iter().enumerate() {
            let m = self.animator.poses().part(self.actor, i);
            tints.push(self.animator.poses().tint(self.actor, i, sub.base_color));
            let range = sub.index_start as usize..(sub.index_start + sub.index_count) as usize;
            let mut ids: Vec<u32> = mesh.indices[range].to_vec();
            ids.sort_unstable();
            ids.dedup();
            for v in ids {
                let vert = &mut mesh.vertices[v as usize];
                let p = m.transform_point3(Vec3::from_array(vert.position)) * tf.scale;
                let n = m.transform_vector3(Vec3::from_array(vert.normal)).normalize_or(Vec3::Y);
                vert.position = p.to_array();
                vert.normal = n.to_array();
            }
        }
        for (sub, c) in mesh.submeshes.iter_mut().zip(tints) {
            sub.base_color = c;
        }
        mesh
    }
}

/// Pictures laid out from left to right: mesh plus the yaw it is shown at.
struct Sheet {
    title: String,
    cells: Vec<(MeshAsset, f32)>,
    spacing: f32,
    height: f32,
}

fn render(renderer: &mut HeadlessRenderer, out: &std::path::Path, sheet: Sheet, aspect: f32) {
    let mut world = World::new(WorldId(1));
    let ground = world.spawn(Transform3D::from_translation(Vec3::new(0.0, -0.05, 0.0)));
    world.meshes.insert(ground, PrimitiveMesh::Box { half_extents: Vec3::new(60.0, 0.05, 60.0) });
    world.styles.insert(
        ground,
        SurfaceStyle { base_color: [0.30, 0.30, 0.31], ember_intensity: 0.0, material_id: 200 },
    );
    let n = sheet.cells.len() as f32;
    let mut low = f32::MAX;
    for (i, (mesh, yaw)) in sheet.cells.into_iter().enumerate() {
        low = mesh.vertices.iter().fold(low, |a, v| a.min(v.position[1]));
        let mut mesh = mesh;
        mesh.name = format!("cell_{i}");
        renderer.register_mesh_asset(&mesh);
        let id = world.spawn(Transform3D {
            position: Vec3::new((i as f32 - (n - 1.0) * 0.5) * sheet.spacing, 0.0, 0.0),
            rotation: Quat::from_rotation_y(yaw),
            scale: Vec3::ONE,
        });
        world.mesh_assets.insert(id, MeshAssetRef(mesh.name.clone()));
        world.styles.insert(
            id,
            SurfaceStyle { base_color: [0.3; 3], ember_intensity: 0.0, material_id: 20 },
        );
    }
    // Plain studio light, so that shapes can be judged apart from the game's night.
    let wide = n * sheet.spacing;
    for (x, y, z, k) in [(-0.45, 1.1, 0.9, 1.0), (0.35, 0.6, 1.2, 0.55)] {
        let id = world.spawn(Transform3D::from_translation(Vec3::new(x * wide, y * sheet.height + 1.5, z * wide.max(3.0))));
        world.lights.insert(id, PointLight { color: [1.0; 3], intensity: 3.2 * k, radius: 4.0 * wide.max(4.0) });
    }
    println!("{}: lowest vertex {low:.3} m", sheet.title);
    // Long lens so that every cell is seen nearly straight on.
    let view_h = (sheet.height * 1.12).max(n * sheet.spacing / aspect);
    let fov: f32 = 9.0;
    let dist = view_h * 0.5 / (fov.to_radians() * 0.5).tan();
    let cam = CameraBookmark {
        name: sheet.title.clone(),
        eye: Vec3::new(0.0, sheet.height * 0.5 + dist * 0.10, dist),
        target: Vec3::new(0.0, sheet.height * 0.47, 0.0),
        fov_y_deg: fov,
    };
    let flags = RenderFlags {
        fog: false,
        volumetric_fog: false,
        hud: false,
        ..RenderFlags::default()
    };
    renderer
        .render_to_png(&world, &cam, flags, &out.join(format!("{}.png", sheet.title)))
        .expect("render sheet");
}

/// People in a lit street, drawn the way the game draws them. Prints what that costs.
fn crowd(out: &std::path::Path) {
    let mut world = World::new(WorldId(1));
    let ground = world.spawn(Transform3D::from_translation(Vec3::new(0.0, -0.05, 0.0)));
    world.meshes.insert(ground, PrimitiveMesh::Box { half_extents: Vec3::new(40.0, 0.05, 40.0) });
    world.styles.insert(
        ground,
        SurfaceStyle { base_color: [0.30, 0.30, 0.31], ember_intensity: 0.0, material_id: 200 },
    );
    for (x, z) in [(-3.5, -1.0), (3.5, -3.0)] {
        let id = world.spawn(Transform3D::from_translation(Vec3::new(x, 3.4, z)));
        world.lights.insert(id, PointLight { color: [1.0, 0.95, 0.88], intensity: 2.4, radius: 11.0 });
    }
    let cam = CameraBookmark {
        name: "crowd".into(),
        eye: Vec3::new(0.0, 2.2, 7.5),
        target: Vec3::new(0.0, 1.0, -2.0),
        fov_y_deg: 52.0,
    };
    let mut renderer = HeadlessRenderer::new(1920, 1080).expect("renderer");
    renderer.load_builtin_meshes();
    let mut report = |world: &World, label: &str| {
        let path = out.join("crowd.png");
        let mut runs: Vec<_> = (0..9)
            .map(|_| renderer.render_to_png(world, &cam, RenderFlags::default(), &path).expect("crowd"))
            .collect();
        runs.sort_by(|a, b| a.cpu_encode_ms.total_cmp(&b.cpu_encode_ms));
        let m = &runs[4];
        println!(
            "{label}: {} draw calls, {} triangles, encode {:.2} ms, frame with readback {:.2} ms, {}",
            m.draw_calls, m.triangles, m.cpu_encode_ms, m.total_frame_ms, m.adapter_name
        );
    };
    report(&world, "empty street");
    // Half of them stand behind the camera, as in the cafe.
    let people = [&NAMES[8..], &NAMES[1..2]].concat();
    let acts = [Activity::Free, Activity::Sit, Activity::SitTalk, Activity::SitDrink, Activity::Chat, Activity::Sweep, Activity::Stare, Activity::Panic];
    for i in 0..70 {
        let (row, col) = ((i % 35) / 7, (i % 35) % 7);
        let shift = if row % 2 == 0 { 0.0 } else { 0.6 };
        let z = 1.5 - row as f32 * 2.6;
        let id = world.spawn(Transform3D {
            position: Vec3::new(col as f32 * 1.25 - 4.0 + shift, 0.0, if i < 35 { z } else { 16.0 - z }),
            rotation: Quat::from_rotation_y(std::f32::consts::PI + ((i * 37) % 11) as f32 * 0.22 - 1.1),
            scale: Vec3::ONE,
        });
        world.mesh_assets.insert(id, MeshAssetRef(people[(i * 3 + row) % people.len()].into()));
        world.styles.insert(id, SurfaceStyle { base_color: [0.3; 3], ember_intensity: 0.0, material_id: 20 });
        world.npcs.insert(
            id,
            NpcComponent { role: NpcRole::Watchman, dialogue_id: String::new(), talked: false, activity: acts[i % acts.len()] },
        );
        if i == 0 {
            report(&world, "one person");
        }
        if i == 34 {
            report(&world, "35 people");
        }
    }
    report(&world, "70 people, 35 in view");
    // What posing costs per frame, apart from drawing.
    for (label, view) in [("posing all 70", false), ("posing what the camera sees", true)] {
        let mut animator = ActorAnimator::default();
        let mut times = Vec::new();
        for _ in 0..400 {
            if view {
                animator.set_view(cam.eye, cam.target, cam.fov_y_deg, 16.0 / 9.0);
            }
            let start = std::time::Instant::now();
            animator.update(&world, 1.0 / 60.0);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        println!("{label}: median {:.2} ms, 95% {:.2} ms", times[200], times[380]);
    }
}

/// Who should play whom in the prologue's level, by the name of the person.
const RECAST: [(&str, &str); 50] = [
    ("stuck_van", "waiter"), ("helped_van", "waiter"), ("stuck_boy", "child"), ("helped_boy", "child"),
    ("cafe_friend", "cafe_friend"), ("cafe_barista", "barista"), ("cafe_chess_b", "jogger_old"),
    ("cafe_student", "student_girl"), ("cafe_date_a", "office_worker"), ("cafe_date_b", "student_girl"),
    ("cafe_terrace_b", "mother"), ("cafe_queue_a", "office_worker"), ("cafe_queue_b", "mother"),
    ("cafe_sweeper", "waiter"),
    ("street_walker_01", "mother"), ("street_walker_02", "office_worker"), ("street_walker_03", "child"),
    ("street_walker_05", "builder"), ("street_walker_06", "waitress"), ("street_walker_07", "student_girl"),
    ("street_walker_09", "office_worker"), ("street_walker_10", "child"), ("street_walker_12", "builder"),
    ("street_walker_13", "waitress"), ("street_walker_14", "student_girl"), ("street_walker_15", "mother"),
    ("street_walker_16", "office_worker"), ("street_walker_17", "child"), ("street_walker_18", "jogger_old"),
    ("street_walker_19", "builder"), ("street_walker_20", "waitress"), ("street_walker_21", "student_girl"),
    ("street_walker_23", "office_worker"), ("street_walker_24", "child"), ("street_walker_27", "waitress"),
    ("street_tram_0", "office_worker"), ("street_tram_1", "mother"), ("street_tram_3", "student_girl"),
    ("street_queue_0", "builder"), ("street_queue_2", "mother"), ("street_queue_3", "student_girl"),
    ("street_chat_0b", "mother"), ("street_chat_1a", "office_worker"), ("street_chat_1b", "waitress"),
    ("street_chat_2a", "builder"), ("street_chat_2b", "market_woman"), ("street_chat_3a", "teenager"),
    ("street_chat_3b", "student_girl"), ("street_sweeper_1", "builder"), ("camp_cook", "market_woman"),
];

/// Everybody of a level in one shared world, as the game would show them, in rows by place.
/// Reads only what it needs from the text, so it also works for levels of a newer format.
fn level_cast(path: &str, lib: &BTreeMap<String, MeshAsset>, sheets: &mut Vec<Sheet>) {
    let text = std::fs::read_to_string(path).expect("level file");
    let field = |line: &str, key: &str| {
        let rest = &line[line.find(key)? + key.len()..];
        Some(rest.trim_start_matches(['(', '"', ' ']).split(['"', ')']).next()?.to_owned())
    };
    let mut stage = Stage::new("hero").with_player(Vec3::new(500.0, 0.0, 0.0));
    let first = stage.actor;
    stage.world.despawn(first);
    let mut people = Vec::new();
    for line in text.lines().filter(|l| l.contains("role: ") && l.contains("facing_yaw")) {
        let name = field(line, "name: ").unwrap();
        let listed = field(line, "mesh_asset: Some").unwrap();
        let mesh = RECAST.iter().find(|(n, _)| *n == name).map_or(listed.as_str(), |(_, m)| m);
        let Some(mesh) = NAMES.iter().find(|n| **n == mesh) else {
            println!("no model {mesh} for {name}");
            continue;
        };
        let at: Vec<f32> = field(line, "position: ").unwrap().split(',').map(|v| v.trim().parse().unwrap()).collect();
        let yaw: f32 = field(line, "facing_yaw: ").unwrap().split(',').next().unwrap().trim().parse().unwrap();
        let act = match field(line, "activity: ").unwrap_or_default().split(',').next().unwrap_or("") {
            "Sit" => Activity::Sit,
            "SitDrink" => Activity::SitDrink,
            "SitTalk" => Activity::SitTalk,
            "Serve" => Activity::Serve,
            "Chat" => Activity::Chat,
            "Sweep" => Activity::Sweep,
            "Cower" => Activity::Cower,
            _ => Activity::Free,
        };
        let id = stage.world.spawn(Transform3D {
            position: Vec3::new(at[0], at[1], at[2]),
            rotation: Quat::from_rotation_y(yaw),
            scale: Vec3::ONE,
        });
        stage.world.names.insert(id, uc_ecs::NameTag(name.clone()));
        stage.world.mesh_assets.insert(id, MeshAssetRef((*mesh).into()));
        stage.world.npcs.insert(
            id,
            NpcComponent { role: NpcRole::Watchman, dialogue_id: String::new(), talked: false, activity: act },
        );
        people.push((name, *mesh, id, act));
    }
    println!("{} people", people.len());
    for _ in 0..200 {
        stage.animator.update(&stage.world, 1.0 / 60.0);
    }
    for (title, start, skip, take) in [
        ("cafe_1", "cafe_", 0, 9), ("cafe_2", "cafe_", 9, 9), ("rest", "", 0, 13),
        ("street_1", "street_", 0, 14), ("street_2", "street_", 14, 14), ("street_3", "street_", 28, 22),
    ] {
        let mut cells = Vec::new();
        for (name, mesh, id, act) in people
            .iter()
            .filter(|p| if start.is_empty() { !p.0.starts_with("cafe_") && !p.0.starts_with("street_") } else { p.0.starts_with(start) })
            .skip(skip)
            .take(take)
        {
            (stage.actor, stage.name) = (*id, mesh);
            let baked = stage.bake(lib);
            let sits = matches!(act, Activity::Sit | Activity::SitDrink | Activity::SitTalk);
            cells.push((if sits { furnish(baked, std::f32::consts::PI) } else { baked }, std::f32::consts::PI + 0.45));
            println!("{title}: {name} = {mesh}");
        }
        sheets.push(Sheet { title: format!("level_{title}"), cells, spacing: 1.15, height: 1.95 });
    }
}

/// People on the flight of stairs of the prologue: a ramp that carries them, steps that show.
fn stairs(out: &std::path::Path, renderer: &mut HeadlessRenderer) {
    for (title, up) in [("stairs_up", 1.0_f32), ("stairs_down", -1.0)] {
        let mut world = World::new(WorldId(1));
        let (rise, run) = (2.9_f32, 4.4_f32);
        for i in 0..18 {
            // Sixteen steps and a slab at either end.
            let (z, top, deep) = match i {
                16 => (-2.0, 0.05, 2.0),
                17 => (run + 2.0, rise + 0.02, 2.0),
                i => ((i as f32 + 0.5) * run / 16.0, (i as f32 + 1.0) * rise / 16.0 - 0.01, run / 32.0),
            };
            let half = if i < 16 { top / 2.0 } else { 0.01 };
            let id = world.spawn(Transform3D::from_translation(Vec3::new(0.0, top - half, z)));
            world.names.insert(id, uc_ecs::NameTag(if i < 16 { format!("stairs_hall_{i}") } else { format!("room_floor_{i}") }));
            world.meshes.insert(id, PrimitiveMesh::Box { half_extents: Vec3::new(0.75, half, deep) });
            world.styles.insert(id, SurfaceStyle { base_color: [0.38; 3], ember_intensity: 0.0, material_id: 2 });
        }
        for (i, z) in [-1.6_f32, -0.3, 0.9, 2.1, 3.3, 4.6, 5.9].into_iter().enumerate() {
            let y = (z / run).clamp(0.0, 1.0) * rise;
            let id = world.spawn(Transform3D {
                position: Vec3::new(0.0, y, z),
                rotation: Quat::from_rotation_y(if up > 0.0 { std::f32::consts::PI } else { 0.0 }),
                scale: Vec3::ONE,
            });
            let mesh = ["office_worker", "student_girl", "builder", "mother", "waiter", "hero", "market_woman"][i];
            world.mesh_assets.insert(id, MeshAssetRef(mesh.into()));
            world.styles.insert(id, SurfaceStyle { base_color: [0.3; 3], ember_intensity: 0.0, material_id: 20 });
            world.velocities.insert(id, Velocity(Vec3::Z * up * if i == 3 { 0.0 } else { 1.3 }));
            world.npcs.insert(
                id,
                NpcComponent { role: NpcRole::Watchman, dialogue_id: String::new(), talked: false, activity: Default::default() },
            );
        }
        for z in [-1.0, 5.0] {
            let id = world.spawn(Transform3D::from_translation(Vec3::new(5.0, 6.0, z)));
            world.lights.insert(id, PointLight { color: [1.0; 3], intensity: 3.0, radius: 18.0 });
        }
        let cam = CameraBookmark { name: title.into(), eye: Vec3::new(42.0, 5.5, 2.1), target: Vec3::new(0.0, 2.1, 2.1), fov_y_deg: 7.0 };
        let flags = RenderFlags { fog: false, volumetric_fog: false, hud: false, ..RenderFlags::default() };
        renderer.render_to_png(&world, &cam, flags, &out.join(format!("{title}.png"))).expect("stairs");
    }
}

/// Prints how far planted feet slide and how much the pose depends on the frame rate.
fn measure(lib: &BTreeMap<String, MeshAsset>) {
    for (name, speed) in [("hero", 1.9), ("hero", 3.8), ("hero", 6.2), ("market_woman", 1.2), ("old_man", 0.9), ("stalker", 1.5), ("stalker", 4.35), ("drone", 1.7), ("drone", 4.1)] {
        let mut stage = Stage::new(name);
        let velocity = Vec3::NEG_Z * speed;
        stage.run(1.0, velocity);
        let world_points = |s: &Stage| {
            let at = s.world.transforms[&s.actor].position;
            // Hidden props are shrunk to the origin of the actor; they touch no ground.
            let lifted = |v: Vec3| if v.length() < 1.0e-4 { Vec3::Y * 9.0 } else { v + at };
            s.bake(lib).vertices.iter().map(|v| lifted(Vec3::from_array(v.position))).collect::<Vec<_>>()
        };
        let mut before = world_points(&stage);
        let (mut slide, mut contacts, mut frames, mut low) = (0.0, 0, 0, f32::MAX);
        for _ in 0..120 {
            stage.step(1.0 / 60.0, velocity);
            let now = world_points(&stage);
            low = now.iter().fold(low, |a, p| a.min(p.y));
            // The least moving point on the floor is the contact point.
            let contact = before
                .iter()
                .zip(&now)
                .filter(|(a, b)| a.y < 0.006 && b.y < 0.006)
                .map(|(a, b)| Vec3::new(a.x - b.x, 0.0, a.z - b.z).length())
                .fold(f32::MAX, f32::min);
            if contact < f32::MAX {
                slide += contact;
                contacts += 1;
            }
            frames += 1;
            before = now;
        }
        let at_rate = |hz: f32| {
            let mut s = Stage::new(name);
            for _ in 0..(1.5 * hz) as usize {
                s.step(1.0 / hz, velocity);
            }
            for _ in 0..(0.5 * hz) as usize {
                s.step(1.0 / hz, Vec3::ZERO);
            }
            s.bake(lib)
        };
        let (slow, fast) = (at_rate(10.0), at_rate(240.0));
        let off = slow.vertices.iter().zip(&fast.vertices).fold(0.0_f32, |a, (p, q)| {
            a.max(Vec3::from_array(p.position).distance(Vec3::from_array(q.position)))
        });
        println!(
            "{name} {speed} m/s: slide {:.2} mm/frame, on the ground {contacts}/{frames} frames, lowest {low:.3} m, 10 vs 240 fps differ {off:.3} m",
            1000.0 * slide / contacts.max(1) as f32
        );
    }
}

/// Chair and table, so that sitting can be judged.
fn furnish(mut mesh: MeshAsset, front: f32) -> MeshAsset {
    let sub = mesh.submeshes.len();
    let ahead = if front == 0.0 { 1.0 } else { -1.0 };
    let mut add = |c: Vec3, h: Vec3| {
        for axis in 0..3 {
            for side in [-1.0_f32, 1.0] {
                let mut n = [0.0; 3];
                n[axis] = side;
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let first = mesh.vertices.len() as u32;
                for (a, z) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let mut o = [0.0; 3];
                    (o[axis], o[u], o[v]) = (side, a, z);
                    let mut vert = mesh.vertices[0];
                    vert.position = (c + h * Vec3::from_array(o)).to_array();
                    vert.normal = n;
                    mesh.vertices.push(vert);
                }
                let order = if side > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
                mesh.indices.extend(order.map(|k| first + k));
            }
        }
    };
    let start = mesh.submeshes.iter().map(|s| s.index_start + s.index_count).max().unwrap_or(0);
    add(Vec3::new(0.0, 0.435, 0.0), Vec3::new(0.21, 0.015, 0.21));
    add(Vec3::new(0.0, 0.70, -0.20 * ahead), Vec3::new(0.20, 0.10, 0.012));
    for (x, z) in [(0.19, 0.19), (-0.19, 0.19), (0.19, -0.19), (-0.19, -0.19)] {
        add(Vec3::new(x, 0.21, z), Vec3::new(0.012, 0.21, 0.012));
    }
    add(Vec3::new(0.0, 0.735, 0.62 * ahead), Vec3::new(0.34, 0.015, 0.34));
    add(Vec3::new(0.0, 0.36, 0.62 * ahead), Vec3::new(0.025, 0.36, 0.025));
    let mut part = mesh.submeshes[sub - 1].clone();
    part.index_start = start;
    part.index_count = mesh.indices.len() as u32 - start;
    part.base_color = [0.45; 3];
    mesh.submeshes.push(part);
    mesh
}

/// Everyday activities, panic, sitting down, crowd variety and faces.
fn acts(lib: &BTreeMap<String, MeshAsset>, sheets: &mut Vec<Sheet>) {
    use Activity::*;
    let pi = std::f32::consts::PI;
    let all = [Sit, SitDrink, SitTalk, Serve, Chat, Sweep, Stare, Panic, Cower, Fight, Down];
    let sits = |a: Activity| matches!(a, Sit | SitDrink | SitTalk);
    for name in ["hero", "barista", "waiter", "waitress", "cafe_friend", "office_worker", "student_girl", "builder", "mother", "child", "jogger_old", "old_man", "market_woman", "city_guard"] {
        for (suffix, turn) in [("front", 0.55), ("side", pi * 0.5)] {
            let mut cells = Vec::new();
            for act in all {
                let mut stage = Stage::person(name, 3);
                stage.act(act);
                let ahead = if stage.front() == 0.0 { Vec3::Z } else { Vec3::NEG_Z };
                stage.run(3.1, if act == Panic { ahead * 4.6 } else { Vec3::ZERO });
                let mesh = stage.bake(lib);
                let mesh = if sits(act) { furnish(mesh, stage.front()) } else { mesh };
                cells.push((mesh, stage.front() + turn));
            }
            sheets.push(Sheet { title: format!("act_{name}_{suffix}"), cells, spacing: 1.32, height: 2.0 });
        }
    }

    // One sip, one flinch, sitting down and standing up, moment by moment.
    for name in ["hero", "cafe_friend"] {
        let mut stage = Stage::person(name, 3);
        let front = stage.front();
        let mut cells = Vec::new();
        stage.run(0.5, Vec3::ZERO);
        stage.act(SitDrink);
        for _ in 0..6 {
            cells.push((furnish(stage.bake(lib), front), front + 1.1));
            stage.run(0.2, Vec3::ZERO);
        }
        stage.run(1.0, Vec3::ZERO);
        stage.act(Free);
        for _ in 0..5 {
            cells.push((furnish(stage.bake(lib), front), front + 1.1));
            stage.run(0.2, Vec3::ZERO);
        }
        sheets.push(Sheet { title: format!("seq_{name}_sit_stand"), cells, spacing: 1.30, height: 1.95 });

        let mut stage = Stage::person(name, 3);
        stage.act(SitDrink);
        let mut cells = Vec::new();
        for _ in 0..9 {
            stage.run(0.85, Vec3::ZERO);
            cells.push((furnish(stage.bake(lib), front), front + 0.7));
        }
        sheets.push(Sheet { title: format!("seq_{name}_drink"), cells, spacing: 1.10, height: 1.5 });

        let mut stage = Stage::person(name, 3);
        stage.act(SitDrink);
        stage.run(3.0, Vec3::ZERO);
        let ahead = if front == 0.0 { 1.0 } else { -1.0 };
        let rift = stage.world.spawn(Transform3D::from_translation(Vec3::new(-14.0, 0.0, 48.0 * ahead)));
        stage.world.rift_portals.insert(rift, uc_ecs::RiftPortalComponent {
            category: RiftCategory::Wound,
            active: true,
            sealed: false,
            escalation_timer: 0.0,
            max_escalation: 60.0,
            radius: 3.0,
        });
        stage.act(Stare);
        let mut cells = Vec::new();
        for t in [0.02, 0.08, 0.1, 0.2, 0.4, 0.8, 1.2] {
            stage.run(t, Vec3::ZERO);
            cells.push((furnish(stage.bake(lib), front), front + 0.6));
        }
        sheets.push(Sheet { title: format!("seq_{name}_stare"), cells, spacing: 1.15, height: 1.5 });
    }

    // Panic as a cycle.
    for (k, name) in ["office_worker", "mother", "student_girl"].into_iter().enumerate() {
        let mut stage = Stage::person(name, k * 5 + 2);
        stage.act(Panic);
        stage.run(1.0, Vec3::NEG_Z * 4.6);
        let mut cells = Vec::new();
        for _ in 0..8 {
            stage.run(0.09, Vec3::NEG_Z * 4.6);
            cells.push((stage.bake(lib), pi * 1.42));
        }
        sheets.push(Sheet { title: format!("seq_panic_{name}"), cells, spacing: 1.45, height: 2.0 });
    }

    // The same mesh, twelve different people.
    for name in ["office_worker", "student_girl", "mother", "waitress", "waiter", "builder", "old_man", "market_woman", "teenager", "tram_driver"] {
        let cells = (0..12)
            .map(|i| {
                let mut stage = Stage::person(name, i * 3 + 1);
                stage.run(1.0, Vec3::ZERO);
                (stage.bake(lib), pi + 0.3)
            })
            .collect();
        sheets.push(Sheet { title: format!("variety_{name}"), cells, spacing: 0.95, height: 1.95 });
    }

    // Faces: calm, speaking twice, mid-blink, frightened, three quarter.
    for name in ["hero", "barista", "waiter", "cafe_friend", "waitress", "student_girl", "child"] {
        let mut stage = Stage::person(name, 3);
        let front = stage.front();
        let ahead = if front == 0.0 { 1.0 } else { -1.0 };
        let friend = stage.world.spawn(Transform3D::from_translation(Vec3::new(0.35, 0.0, 1.3 * ahead)));
        stage.world.npcs.insert(
            friend,
            NpcComponent { role: NpcRole::Watchman, dialogue_id: String::new(), talked: false, activity: Chat },
        );
        stage.act(Chat);
        let mut cells = Vec::new();
        let mut face = |stage: &Stage, turn: f32| {
            let mut mesh = stage.bake(lib);
            let sub = |n: &str| mesh.submeshes.iter().find(|s| s.name.contains(n)).map(|s| s.index_start as usize);
            let eye = sub("iris").map_or(1.6, |i| mesh.vertices[mesh.indices[i] as usize].position[1]);
            for v in &mut mesh.vertices {
                v.position[1] -= eye - 0.20;
            }
            cells.push((mesh, front + turn));
        };
        for t in [1.0, 1.7, 1.9] {
            stage.run(t, Vec3::ZERO);
            face(&stage, 0.15);
        }
        // Waits for a blink.
        for _ in 0..600 {
            stage.step(1.0 / 60.0, Vec3::ZERO);
            let lid = lib[name].submeshes.iter().position(|s| s.name.ends_with("_lid")).expect("lids");
            let m = stage.animator.poses().part(stage.actor, lid);
            if m.transform_vector3(Vec3::Y).length() > 0.9 {
                break;
            }
        }
        face(&stage, 0.15);
        stage.act(Stare);
        stage.run(0.5, Vec3::ZERO);
        face(&stage, 0.15);
        face(&stage, 0.9);
        sheets.push(Sheet { title: format!("face_{name}"), cells, spacing: 0.36, height: 0.36 });
    }
}

/// What a figure does at picture `n`: its velocity.
type Act = Box<dyn FnMut(&mut Stage, usize) -> Vec3>;

/// Running, starting, stopping, turning, and one-off actions, moment by moment.
fn moves(lib: &BTreeMap<String, MeshAsset>, sheets: &mut Vec<Sheet>) {
    let pi = std::f32::consts::PI;
    let fwd = Vec3::NEG_Z;
    let mut strip = |title: &str, stage: &mut Stage, n: usize, dt: f32, spacing: f32, height: f32, mut each: Act| {
        let front = stage.front();
        let (mut side, mut back, mut face) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..n {
            let v = each(stage, k);
            stage.run(dt, v);
            let m = stage.bake(lib);
            side.push((m.clone(), front - pi * 0.5));
            back.push((m.clone(), front + pi - 0.12));
            face.push((m, front + 0.75));
        }
        for (view, cells) in [("side", side), ("behind", back), ("front", face)] {
            sheets.push(Sheet { title: format!("mv_{title}_{view}"), cells, spacing, height });
        }
    };
    let runner = |v: f32| {
        let mut s = Stage::person("hero", 3);
        s.player().sprinting = v > 5.0;
        if v > 0.0 {
            s.run(1.5, fwd * v);
        } else {
            s.run(0.5, Vec3::ZERO);
        }
        s
    };
    let cycle = |v: f32| (0.55 + 0.46 * v) / v;
    strip("sprint", &mut runner(6.2), 8, cycle(6.2) / 8.0, 1.45, 1.95, Box::new(move |_, _| fwd * 6.2));
    strip("jog", &mut runner(3.8), 8, cycle(3.8) / 8.0, 1.45, 1.95, Box::new(move |_, _| fwd * 3.8));
    let mut tired = runner(6.2);
    tired.player().stamina = 2.0;
    tired.run(4.0, fwd * 6.2);
    strip("tired", &mut tired, 8, cycle(6.2) / 8.0, 1.45, 1.95, Box::new(move |_, _| fwd * 6.2));
    strip("start_stop", &mut runner(0.0), 10, 0.09, 1.30, 1.95, Box::new(move |_, k| if k < 5 { fwd * 6.2 } else { Vec3::ZERO }));
    strip("bank", &mut runner(6.2), 8, 0.07, 1.45, 1.95, Box::new(move |s, _| {
        let id = s.actor;
        let tf = s.world.transforms.get_mut(&id).unwrap();
        for _ in 0..4 {
            tf.rotation *= Quat::from_rotation_y(0.045);
        }
        fwd * 6.2
    }));
    // Something is right behind.
    let mut chased = runner(6.2);
    let hunter = Stage::new("drone").monster().clone();
    let id = chased.world.spawn(Transform3D::default());
    chased.world.monsters.insert(id, MonsterState { alert: AlertState::Chasing, ..hunter });
    let at = chased.world.transforms[&chased.actor].position;
    let follow = move |s: &mut Stage| {
        let p = s.world.transforms[&s.actor].position;
        s.world.transforms.get_mut(&id).unwrap().position = p + Vec3::new(1.2, 0.0, 5.0);
    };
    chased.world.transforms.get_mut(&id).unwrap().position = at + Vec3::Z * 5.0;
    for _ in 0..90 {
        follow(&mut chased);
        chased.step(1.0 / 60.0, fwd * 6.2);
    }
    strip("chased", &mut chased, 10, 0.25, 1.35, 1.95, Box::new(move |s, _| { follow(s); fwd * 6.2 }));

    for (title, g) in [
        ("open_door", Gesture::OpenDoor),
        ("shoulder_door", Gesture::ShoulderDoor),
        ("pick_up", Gesture::PickUp),
        ("pour", Gesture::PourOil),
        ("ignite", Gesture::Ignite),
        ("throw", Gesture::ThrowBell),
        ("key", Gesture::TurnKey),
        ("push", Gesture::PushHeavy),
        ("help", Gesture::HelpUp),
    ] {
        let mut s = runner(0.0);
        let id = s.actor;
        s.animator.play(id, g);
        let hold = matches!(g, Gesture::PushHeavy | Gesture::PourOil);
        let dt = if hold { 0.15 } else { g.length() / 9.0 };
        strip(title, &mut s, 9, dt, 1.35, 1.95, Box::new(move |s, _| {
            if hold {
                let id = s.actor;
                s.animator.play(id, g);
            }
            Vec3::ZERO
        }));
    }
    let mut s = runner(0.0);
    let id = s.actor;
    s.animator.carry(id, Some(uc_render::Carried::Fuse));
    strip("fuse", &mut s, 6, 0.3, 1.35, 1.95, Box::new(move |_, k| if k < 3 { Vec3::ZERO } else { fwd * 3.0 }));
    let mut s = Stage::person("mother", 3);
    s.run(0.5, Vec3::ZERO);
    let id = s.actor;
    s.animator.play(id, Gesture::Thank);
    strip("thank", &mut s, 7, 0.27, 1.35, 1.95, Box::new(|_, _| Vec3::ZERO));
    let mut s = Stage::person("hero", 3);
    s.run(6.0, Vec3::ZERO);
    strip("idle", &mut s, 10, 3.25, 1.30, 1.95, Box::new(|_, _| Vec3::ZERO));
    let mut s = Stage::person("cafe_friend", 3);
    s.run(6.0, Vec3::ZERO);
    strip("idle_friend", &mut s, 10, 4.5, 1.30, 1.95, Box::new(|_, _| Vec3::ZERO));
    let mut s = runner(0.0);
    s.player().strike_cooldown = 0.65;
    strip("strike", &mut s, 9, 0.06, 1.35, 1.95, Box::new(|_, _| Vec3::ZERO));
    let mut s = runner(0.0);
    s.player().health -= 25.0;
    strip("hurt", &mut s, 9, 0.09, 1.35, 1.95, Box::new(|_, _| Vec3::ZERO));

    // Creeping along a wall on either side.
    for (title, x) in [("wall_left", -0.62_f32), ("wall_right", 0.62)] {
        let mut s = Stage::person("hero", 3);
        let wall = s.world.spawn(Transform3D::from_translation(Vec3::new(x + 0.1 * x.signum(), 1.5, 0.0)));
        s.world.meshes.insert(wall, PrimitiveMesh::Box { half_extents: Vec3::new(0.1, 1.5, 30.0) });
        let id = s.actor;
        s.world.transforms.get_mut(&id).unwrap().scale.y = 1.1 / 1.8;
        s.player().crouching = true;
        s.run(1.0, Vec3::ZERO);
        strip(title, &mut s, 8, 0.12, 1.35, 1.95, Box::new(move |_, k| if k < 2 { Vec3::ZERO } else { fwd * 1.9 }));
    }

    // Dodging a swing.
    let mut s = runner(0.0);
    let mut swing = Stage::new("drone").monster().clone();
    swing.brain.attack_windup = 0.4;
    swing.brain.attack_windup_total = 0.45;
    let id = s.world.spawn(Transform3D::from_translation(Vec3::new(0.0, 0.0, -1.6)));
    s.world.monsters.insert(id, swing);
    strip("dodge", &mut s, 8, 0.07, 1.35, 1.95, Box::new(move |s, k| {
        if k == 5 {
            s.world.monsters.get_mut(&id).unwrap().brain.attack_windup = 0.0;
        }
        Vec3::ZERO
    }));

    let mut s = Stage::person("drone", 2);
    let door = s.world.spawn(Transform3D::from_translation(Vec3::new(0.0, 1.0, -0.6)));
    s.world.meshes.insert(door, PrimitiveMesh::Box { half_extents: Vec3::new(0.6, 1.0, 0.03) });
    s = s.with_player(Vec3::new(0.0, 0.0, -3.0));
    s.monster().alert = AlertState::Chasing;
    s.run(1.0, Vec3::ZERO);
    strip("scratch", &mut s, 8, 0.11, 1.10, 1.25, Box::new(|_, _| Vec3::ZERO));

    let mut s = Stage::person("drone", 2).with_player(Vec3::new(0.0, 0.0, -9.0));
    for x in [-0.55, 0.55] {
        let w = s.world.spawn(Transform3D::from_translation(Vec3::new(x, 1.0, 0.0)));
        s.world.meshes.insert(w, PrimitiveMesh::Box { half_extents: Vec3::new(0.2, 1.0, 20.0) });
    }
    s.monster().alert = AlertState::Chasing;
    s.run(0.6, fwd * 1.0);
    strip("squeeze", &mut s, 8, 0.12, 1.10, 1.25, Box::new(move |_, _| fwd * 1.0));

    // Under a lintel at 2.1 m.
    let mut s = Stage::person("stalker", 2).with_player(Vec3::new(0.0, 0.0, -9.0));
    let beam = s.world.spawn(Transform3D::from_translation(Vec3::new(0.0, 2.5, -2.4)));
    s.world.meshes.insert(beam, PrimitiveMesh::Box { half_extents: Vec3::new(2.0, 0.4, 0.2) });
    s.monster().alert = AlertState::Searching;
    s.run(0.3, fwd * 1.5);
    strip("duck", &mut s, 8, 0.28, 2.2, 3.1, Box::new(move |_, _| fwd * 1.5));

    let mut s = Stage::person("stalker", 2).with_player(Vec3::new(0.0, 0.0, -9.0));
    s.run(0.5, Vec3::ZERO);
    let id = s.actor;
    s.animator.play(id, Gesture::TearDoor);
    strip("tear_door", &mut s, 9, 0.2, 2.2, 3.1, Box::new(|_, _| Vec3::ZERO));
}

/// Coming out of the Rift, being hit, burning; small and large bodies.
fn monsters(lib: &BTreeMap<String, MeshAsset>, sheets: &mut Vec<Sheet>) {
    let pi = std::f32::consts::PI;
    let scaled = |name, number, k: f32| {
        let mut stage = Stage::person(name, number).with_player(Vec3::new(1.5, 0.0, -14.0));
        let id = stage.actor;
        stage.world.transforms.get_mut(&id).unwrap().scale = Vec3::splat(k);
        stage
    };
    for (name, times, spacing, height) in [
        ("drone", [0.02, 0.13, 0.13, 0.1, 0.12, 0.2, 0.25, 0.4], 1.3, 1.6),
        ("stalker", [0.05, 0.6, 0.6, 0.6, 0.6, 0.6, 0.4, 1.2], 2.4, 3.1),
    ] {
        let mut stage = scaled(name, 2, 1.0);
        stage.monster().brain.dormant = true;
        stage.run(0.5, Vec3::ZERO);
        stage.monster().brain.dormant = false;
        let mut cells = Vec::new();
        for t in times {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(lib), pi - 0.7));
        }
        sheets.push(Sheet { title: format!("mon_{name}_emerge"), cells, spacing, height });

        let mut stage = scaled(name, 2, 1.0);
        stage.run(0.5, Vec3::ZERO);
        stage.monster().hp -= 20.0;
        stage.monster().brain.knockback = Vec3::new(1.0, 0.0, 2.0);
        let mut cells = Vec::new();
        for t in [0.02, 0.05, 0.07, 0.1, 0.1, 0.2] {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(lib), pi - 0.7));
        }
        sheets.push(Sheet { title: format!("mon_{name}_hit"), cells, spacing, height });

        let mut stage = scaled(name, 2, 1.0);
        stage.run(0.5, Vec3::ZERO);
        stage.monster().burn_timer = 9.0;
        let mut cells = Vec::new();
        for t in [0.3, 0.4, 0.4] {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(lib), pi - 0.7));
        }
        stage.monster().alive = false;
        for t in [0.3, 0.4, 0.5, 0.6, 0.4] {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(lib), pi - 0.7));
        }
        sheets.push(Sheet { title: format!("mon_{name}_burn"), cells, spacing: spacing * 1.15, height });
    }
    let (mut pack, mut sniff) = (Vec::new(), Vec::new());
    for (i, k) in [0.7, 0.85, 1.0, 1.15, 0.8, 1.3, 0.95].into_iter().enumerate() {
        let mut stage = scaled("drone", i, k);
        stage.monster().alert = AlertState::Chasing;
        stage.run(1.0 + 0.07 * i as f32, Vec3::NEG_Z * 4.6);
        pack.push((stage.bake(lib), pi * 0.6));
        let mut stage = scaled("drone", i, k);
        stage.monster().alert = AlertState::Searching;
        stage.run(1.2 + 0.4 * i as f32, Vec3::ZERO);
        sniff.push((stage.bake(lib), pi - 0.7));
    }
    sheets.push(Sheet { title: "mon_pack_run".into(), cells: pack, spacing: 1.35, height: 1.3 });
    sheets.push(Sheet { title: "mon_pack_sniff".into(), cells: sniff, spacing: 1.35, height: 1.3 });
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "pose_sheets".into()));
    let filter = args.next().unwrap_or_default();
    let (w, h) = (1600, 640);
    let aspect = w as f32 / h as f32;
    let lib = ProceduralMeshLibrary::builtin();
    let mut renderer = HeadlessRenderer::new(w, h).expect("renderer");
    let mut sheets = Vec::new();
    if filter == "crowd" {
        return crowd(&out);
    }
    if filter == "stairs" {
        renderer.load_builtin_meshes();
        return stairs(&out, &mut renderer);
    }
    if filter == "level" {
        level_cast(&args.next().expect("path of the level"), &lib, &mut sheets);
    }
    if filter == "measure" {
        return measure(&lib);
    }
    let pi = std::f32::consts::PI;

    for name in NAMES {
        let mesh = &lib[name];
        println!("{name}: {} tris, {} submeshes, {:.2} m", mesh.triangle_count(), mesh.submeshes.len(), mesh.height());
        let back = pi;
        let (spacing, height) = match name {
            "stalker" => (2.2, 3.0),
            "drone" => (1.0, 1.0),
            _ => (1.25, 1.95),
        };
        let mut idle = Stage::new(name);
        idle.run(1.0, Vec3::ZERO);
        let posed = idle.bake(&lib);
        sheets.push(Sheet {
            title: format!("{name}_turn"),
            cells: vec![
                (mesh.clone(), back),
                (posed.clone(), back),
                (posed.clone(), back + 0.7),
                (posed.clone(), back + pi * 0.5),
                (posed, back + pi),
            ],
            spacing,
            height,
        });
    }

    // Gaits: eight moments of one cycle, seen from the side, then from the front.
    let forward = Vec3::NEG_Z;
    for (title, name, speed, crouch, sprint) in [
        ("hero_walk", "hero", 1.9, false, false),
        ("hero_jog", "hero", 3.8, false, false),
        ("hero_sprint", "hero", 6.2, false, true),
        ("hero_crouch", "hero", 1.9, true, false),
        ("stalker_stalk", "stalker", 1.5, false, false),
        ("stalker_chase", "stalker", 4.35, false, true),
        ("drone_patrol", "drone", 1.7, false, false),
        ("drone_chase", "drone", 4.1, false, true),
    ] {
        let (spacing, height) = match name {
            "stalker" => (2.6, 3.0),
            "drone" => (1.05, 1.0),
            _ => (1.35, 1.85),
        };
        let mut stage = Stage::new(name).with_player(Vec3::new(0.0, 0.0, -40.0));
        if name == "hero" {
            stage = Stage::new(name);
            let p = stage.player();
            p.crouching = crouch;
            p.sprinting = sprint;
            if crouch {
                let id = stage.actor;
                stage.world.transforms.get_mut(&id).unwrap().scale.y = 1.1 / 1.8;
            }
        } else if sprint {
            stage.monster().alert = AlertState::Chasing;
        }
        stage.run(1.2, forward * speed);
        let cycle = match name {
            "stalker" => 0.90 + 0.62 * speed,
            "drone" => 0.35 + 0.24 * speed,
            _ => 0.55 + 0.46 * speed,
        };
        let mut side = Vec::new();
        let mut front = Vec::new();
        for _ in 0..6 {
            stage.run(cycle / speed / 6.0, forward * speed);
            let m = stage.bake(&lib);
            side.push((m.clone(), -pi * 0.5));
            front.push((m, pi * 0.8));
        }
        for (suffix, cells) in [("side", side), ("front", front)] {
            sheets.push(Sheet { title: format!("{title}_{suffix}"), cells, spacing, height });
        }
    }

    // Hero odds and ends.
    let mut cells = Vec::new();
    let mut stage = Stage::new("hero");
    stage.run(0.5, Vec3::ZERO);
    stage.player().strike_cooldown = 0.65;
    for step in [2, 3, 4, 3, 5, 8] {
        for _ in 0..step {
            stage.step(1.0 / 60.0, Vec3::ZERO);
        }
        cells.push((stage.bake(&lib), pi - 0.7));
    }
    sheets.push(Sheet { title: "hero_strike".into(), cells, spacing: 1.35, height: 1.9 });

    let mut cells = Vec::new();
    for (crouch, vel) in [
        (true, Vec3::ZERO),
        (false, Vec3::X * 3.8),
        (false, Vec3::Z * 3.0),
        (false, Vec3::new(2.7, 0.0, -2.7)),
    ] {
        let mut stage = Stage::new("hero");
        stage.player().crouching = crouch;
        if crouch {
            let id = stage.actor;
            stage.world.transforms.get_mut(&id).unwrap().scale.y = 1.1 / 1.8;
        }
        stage.run(1.0, vel);
        let m = stage.bake(&lib);
        cells.push((m.clone(), pi + 0.5));
        cells.push((m, -pi * 0.5));
    }
    sheets.push(Sheet { title: "hero_misc".into(), cells, spacing: 1.25, height: 1.9 });

    // Monster reactions.
    for name in ["stalker", "drone"] {
        let (spacing, height) = if name == "stalker" { (2.6, 3.1) } else { (1.1, 1.1) };
        let near = if name == "stalker" { 1.6 } else { 1.2 };
        let mut cells = Vec::new();
        let mut stage = Stage::new(name).with_player(Vec3::new(1.5, 0.0, -4.0));
        stage.monster().alert = AlertState::Suspicious;
        stage.monster().last_known_pos = Some(Vec3::new(2.5, 0.0, -4.0));
        stage.run(1.0, Vec3::ZERO);
        cells.push((stage.bake(&lib), pi - 0.3));
        stage.monster().alert = AlertState::Searching;
        stage.run(1.0, Vec3::ZERO);
        cells.push((stage.bake(&lib), pi - 0.8));
        let player = Vec3::new(0.0, 0.0, -near);
        let mut stage = Stage::new(name).with_player(player);
        // Notices the player.
        stage.monster().alert = AlertState::Suspicious;
        stage.monster().last_known_pos = Some(player);
        stage.monster().brain.reaction = 0.5;
        stage.run(0.25, Vec3::ZERO);
        cells.push((stage.bake(&lib), pi - 0.6));
        // Held by thread.
        let mut held = Stage::new(name).with_player(player);
        held.monster().alert = AlertState::Staggered;
        held.monster().brain.pinned = true;
        held.monster().stagger_timer = 0.1;
        for t in [1.0, 0.5] {
            held.run(t, Vec3::ZERO);
            cells.push((held.bake(&lib), pi - 0.6));
        }
        sheets.push(Sheet { title: format!("{name}_react"), cells, spacing, height });

        // A whole swing on the simulation's clock; the fifth cell is the tick that hurts.
        let mut cells = Vec::new();
        stage.monster().brain.reaction = 0.0;
        stage.monster().alert = AlertState::Chasing;
        stage.run(0.5, Vec3::ZERO);
        let total = if name == "stalker" { 0.65 } else { 0.45 };
        let ticks = (total * 60.0_f32).round() as i32;
        for tick in 0..=ticks + 24 {
            let brain = &mut stage.monster().brain;
            brain.attack_windup_total = total;
            brain.attack_windup = (total * (1.0 - tick as f32 / ticks as f32)).max(0.0);
            brain.attack_recovery = if tick >= ticks { 0.4 - (tick - ticks) as f32 / 60.0 } else { 0.0 };
            stage.step(1.0 / 60.0, Vec3::ZERO);
            let at = [0.2, 0.5, 0.86, 0.95].map(|q: f32| (q * ticks as f32) as i32);
            if at.contains(&tick) || tick == ticks || tick == ticks + 14 {
                cells.push((stage.bake(&lib), pi - 0.8));
            }
        }
        sheets.push(Sheet { title: format!("{name}_attack"), cells, spacing, height });

        let mut cells = Vec::new();
        let mut stage = Stage::new(name);
        stage.run(0.5, Vec3::ZERO);
        stage.monster().stagger_timer = 1.6;
        for t in [0.12, 0.6] {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(&lib), pi * 0.4));
        }
        stage.monster().alive = false;
        stage.monster().alert = AlertState::Dead;
        for t in [0.3, 0.3, 0.25, 0.85, 0.4] {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(&lib), pi * 0.4));
        }
        sheets.push(Sheet { title: format!("{name}_death"), cells, spacing: spacing * 1.7, height });
    }

    // Townsfolk talking to a player who stands to their left.
    let mut cells = Vec::new();
    for name in &NAMES[1..5] {
        let mut stage = Stage::new(name).with_player(Vec3::new(-1.2, 0.0, -1.6));
        for t in [2.0, 1.6] {
            stage.run(t, Vec3::ZERO);
            cells.push((stage.bake(&lib), pi));
        }
    }
    sheets.push(Sheet { title: "townsfolk_talk".into(), cells, spacing: 1.2, height: 2.0 });

    // The people of the city: standing, then talking, then walking past.
    let people = &NAMES[8..];
    acts(&lib, &mut sheets);
    moves(&lib, &mut sheets);
    monsters(&lib, &mut sheets);
    for (title, player, speed, turn) in [
        ("people_idle", None, 0.0, 0.25),
        ("people_habit", None, 0.0, 0.25),
        ("people_talk", Some(Vec3::new(-1.2, 0.0, -1.6)), 0.0, 0.25),
        ("people_walk_side", None, 1.2, pi * 0.5),
        ("people_walk_front", None, 1.2, 0.35),
        ("people_back", None, 0.0, pi + 0.4),
    ] {
        let mut cells = Vec::new();
        for (i, name) in people.iter().enumerate() {
            let mut stage = Stage::new(name);
            if let Some(p) = player {
                stage = stage.with_player(p);
            }
            let t = if title == "people_habit" { 8.0 } else { 1.5 + 0.13 * i as f32 };
            stage.run(t, Vec3::NEG_Z * speed);
            cells.push((stage.bake(&lib), pi + turn));
        }
        sheets.push(Sheet { title: title.into(), cells, spacing: 1.25, height: 1.95 });
    }

    for (name, spacing, height) in [
        ("rift_wound", 3.0, 3.9),
        ("market_stall", 3.6, 2.5),
        ("siren_tower", 2.4, 5.2),
        ("radio_post", 1.2, 1.6),
    ] {
        let mesh = &lib[name];
        println!("{name}: {} tris, {} submeshes, {:.2} m", mesh.triangle_count(), mesh.submeshes.len(), mesh.height());
        let cells = [0.0, 0.7, pi * 0.5].map(|a| (mesh.clone(), a)).to_vec();
        sheets.push(Sheet { title: format!("prop_{name}"), cells, spacing, height });
    }

    // Heads and shoulders up close.
    for name in NAMES {
        let mut stage = Stage::new(name);
        stage.run(1.0, Vec3::ZERO);
        let mut mesh = stage.bake(&lib);
        let top = mesh.vertices.iter().map(|v| v.position[1]).fold(0.0, f32::max);
        let cut = if name == "stalker" { 1.15 } else { 0.62 };
        for v in &mut mesh.vertices {
            v.position[1] -= top - cut;
        }
        let back = pi;
        let cells = [0.0, 0.6, pi * 0.5, pi].map(|a| (mesh.clone(), back + a)).to_vec();
        sheets.push(Sheet { title: format!("{name}_close"), cells, spacing: cut * 1.35, height: cut });
    }

    // Everybody in one row at one scale.
    if "cast".contains(&filter) {
        let order = [0, 16, 14, 15, 1, 8, 2, 3, 4, 9, 10, 11, 12, 13, 17, 18, 19, 20, 21, 22, 5, 6];
        let mut cells = Vec::new();
        for name in order.map(|i| NAMES[i]) {
            let mut stage = Stage::new(name);
            stage.run(1.0, Vec3::ZERO);
            let back = pi;
            cells.push((stage.bake(&lib), back + 0.25));
        }
        let mut wide = HeadlessRenderer::new(3400, 480).expect("renderer");
        render(&mut wide, &out, Sheet { title: "cast".into(), cells, spacing: 1.15, height: 3.0 }, 3400.0 / 480.0);
    }

    for sheet in sheets {
        if sheet.title.contains(&filter) {
            render(&mut renderer, &out, sheet, aspect);
        }
    }
}
