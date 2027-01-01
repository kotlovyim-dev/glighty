//! Procedural per-part character motion. Visual only: never feeds back into the simulation.
//!
//! Characters share one rig (see `uc_anim::bone`). Each frame the animator measures how far an
//! entity really moved, places the feet with two-bone IK so that a planted foot stays where it is
//! on the ground, and layers breathing, looking, attacking, staggering and falling on top.
//! Everything is driven by elapsed time or travelled distance, never by the number of frames.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{PI, TAU};

use uc_anim::{CharacterRig, bone as b, character_rig};
use uc_core::{Activity, AlertState, EntityId, Mat4, Quat, Vec3};
use uc_ecs::{MonsterState, PlayerState, Transform3D, World};

mod acts;
use acts::{Folk, Item, Looks, Role};
mod moves;
use moves::{Ground, Motion, Room, Threat, Walls};
pub use moves::{Carried, Gesture, StepPhase};

/// Local matrix for every submesh of an animated entity, indexed by submesh order.
/// Entities or submeshes that are missing here are drawn unposed.
#[derive(Clone, Debug, Default)]
pub struct ActorPoses(pub BTreeMap<EntityId, Vec<Mat4>>, BTreeMap<EntityId, Vec<f32>>);

impl ActorPoses {
    /// Colour of one part of this one person: the same mesh does not mean the same coat.
    pub fn tint(&self, id: EntityId, submesh: usize, base: [f32; 3]) -> [f32; 3] {
        match self.1.get(&id).and_then(|t| t.get(submesh)) {
            Some(k) if *k != 1.0 => base.map(|c| (c * k).min(0.92)),
            _ => base,
        }
    }

    pub fn part(&self, id: EntityId, submesh: usize) -> Mat4 {
        self.0
            .get(&id)
            .and_then(|parts| parts.get(submesh))
            .copied()
            .unwrap_or(Mat4::IDENTITY)
    }
}

/// Where the picture is taken from. Bodies outside it are not posed, distant ones less often.
#[derive(Clone, Copy, Debug)]
struct View {
    eye: Vec3,
    dir: Vec3,
    /// Sine and cosine of half the angle between opposite corners of the picture.
    half: [f32; 2],
}

/// People and monsters farther than this keep their last pose.
const POSE_REACH: f32 = 60.0;

impl View {
    fn sees(&self, at: Vec3, radius: f32) -> bool {
        let v = at - self.eye;
        let along = v.dot(self.dir);
        let off = (v.length_squared() - along * along).max(0.0).sqrt();
        off * self.half[1] - along * self.half[0] < radius
    }

    /// Seconds between two poses of a body at `at`, or `None` when it needs none at all.
    fn pace(&self, at: Vec3, size: f32) -> Option<f32> {
        let far = at.distance(self.eye);
        // The margin keeps shadows alive that fall into the picture from outside.
        if far > POSE_REACH || !self.sees(at + Vec3::Y * size, 1.4 * size + 2.5) {
            return None;
        }
        Some(if far < 18.0 { 0.0 } else if far < 34.0 { 1.0 / 30.0 } else { 1.0 / 14.0 })
    }
}

/// Turns entity movement and state into [`ActorPoses`] once per rendered frame.
#[derive(Clone, Debug, Default)]
pub struct ActorAnimator {
    poses: ActorPoses,
    actors: BTreeMap<EntityId, Actor>,
    view: Option<View>,
    time: f64,
    /// Monsters that wait inside a Rift, to notice the moment they come out.
    waiting: BTreeSet<EntityId>,
    player: Option<EntityId>,
    walls: Walls,
    ground: Ground,
    cast: BTreeMap<EntityId, Role>,
    asked: BTreeMap<EntityId, Gesture>,
    carried: BTreeMap<EntityId, Carried>,
    /// Blows reported by events and where they push.
    blows: BTreeMap<EntityId, Vec3>,
    last_event: Option<u32>,
    /// Tells a door ripped off by the Stalker from one it still has to rip.
    ripped: BTreeSet<EntityId>,
    seen: Option<Seen>,
}

/// Bells in the air, oil pools and whether they burn, Remnants within reach: last frame's.
type Seen = (BTreeSet<EntityId>, BTreeMap<EntityId, bool>, BTreeSet<EntityId>);

impl ActorAnimator {
    /// Tells the animator what the next picture will show, so it can skip everybody else.
    /// Without this every body is posed on every update.
    pub fn set_view(&mut self, eye: Vec3, target: Vec3, fov_y_deg: f32, aspect: f32) {
        let tan = (fov_y_deg.to_radians() * 0.5).tan();
        let half = (tan * (1.0 + aspect * aspect).sqrt()).atan();
        self.view = Some(View {
            eye,
            dir: (target - eye).normalize_or(Vec3::NEG_Z),
            half: [half.sin(), half.cos()],
        });
    }

    /// Advances every character by `dt` seconds of real time.
    ///
    /// `world` must be the one that is drawn, because poses cancel the entity's crouch squash.
    pub fn update(&mut self, world: &World, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let started = self.time > 0.0;
        self.time += dt as f64;
        let same = |id: &EntityId, a: &Actor| world.mesh_assets.get(id).is_some_and(|m| m.0 == a.mesh);
        self.actors.retain(|id, a| same(id, a));
        let actors = &self.actors;
        self.poses.0.retain(|id, _| actors.contains_key(id));
        self.poses.1.retain(|id, _| actors.contains_key(id));
        let player = world
            .primary_player()
            .and_then(|id| Some((id, world.transforms.get(&id)?.position)));
        self.notice_actions(world);
        if let Some((_, at)) = player {
            self.walls.refresh(world, at, self.time);
        }
        self.ground.refresh(world, self.time);
        acts::hand_out_looks(world, &mut self.cast);
        let mut folks: Vec<Folk> = world
            .npcs
            .iter()
            .map(|(id, n)| (*id, n.activity))
            .chain(world.players.iter().map(|(id, p)| (*id, p.activity)))
            .filter_map(|(id, act)| {
                let tf = world.transforms.get(&id)?;
                Some(Folk { id, at: tf.position, facing: tf.rotation * Vec3::NEG_Z, act, speaks: false })
            })
            .collect();
        acts::hold_conversations(&mut folks, self.time);
        let rift = world
            .rift_portals
            .iter()
            .filter(|(_, r)| r.active && !r.sealed)
            .find_map(|(id, _)| world.transforms.get(id))
            .map(|tf| tf.position);

        for (&id, mesh) in &world.mesh_assets {
            let Some(tf) = world.transforms.get(&id) else {
                continue;
            };
            if mesh.0 == "rift_wound" {
                let active = world.rift_portals.get(&id).is_none_or(|r| r.active && !r.sealed);
                let clock = self
                    .actors
                    .entry(id)
                    .or_insert_with(|| Actor::blank(&mesh.0, id, *tf));
                clock.clock += dt as f64;
                self.poses.0.insert(id, rift_pose(clock.clock, active));
                continue;
            }
            let Some(rig) = character_rig(&mesh.0) else {
                continue;
            };
            let monster = world.monsters.get(&id);
            if monster.is_some_and(|m| m.brain.dormant || (!m.alive && tf.position.y < OUT_OF_PLAY_Y)) {
                // Waiting inside a Rift or already cleared away. Shrunk to nothing, and forgotten,
                // so it starts afresh when it steps into play.
                if monster.is_some_and(|m| m.brain.dormant) {
                    self.waiting.insert(id);
                }
                self.actors.remove(&id);
                self.poses.0.insert(id, vec![Mat4::from_scale(Vec3::ZERO); rig.submesh_bones.len()]);
                continue;
            }
            let is_player = world.players.contains_key(&id);
            let me = folks.iter().find(|f| f.id == id);
            let act = me.map_or(Activity::Free, |f| f.act);
            let mut wait = dt;
            if let Some(actor) = self.actors.get_mut(&id) {
                actor.note(act);
                actor.pending += dt;
                wait = actor.pending;
                let pace = self.view.filter(|_| !is_player).map(|v| v.pace(tf.position, tf.scale.y));
                if self.poses.0.contains_key(&id)
                    && pace.is_some_and(|p| p.is_none_or(|p| wait < p - 1.0e-4))
                {
                    continue;
                }
                actor.pending = 0.0;
            }
            let kind = Kind::of(&mesh.0);
            let seed = self.cast.get(&id).map_or(id.index, |r| r.seed);
            let height = self
                .actors
                .get(&id)
                .map_or_else(|| Looks::new(rig, kind, seed).height, |a| a.looks.height);
            let size = height * unit_of(rig, kind) * if is_player { 1.0 } else { tf.scale.y.max(0.05) };
            let touches = is_player || monster.is_some_and(|m| m.alive);
            let close = player.is_some_and(|(_, p)| p.distance(tf.position) < Walls::REACH);
            let sense = Sense {
                rig,
                tf: *tf,
                size,
                seed,
                ground: &self.ground,
                threat: if monster.is_none() { Threat::nearest(world, tf.position) } else { None },
                room: if touches && close {
                    Room::around(&self.walls, tf, rig.turned, size, kind)
                } else {
                    Room::default()
                },
                act,
                speaks: me.is_some_and(|f| f.speaks),
                company: me.and_then(|f| acts::listens_to(f, &folks)),
                danger: danger(world, act, tf.position, rift),
                velocity: world.velocities.get(&id).map_or(Vec3::ZERO, |v| v.0),
                player: world.players.get(&id),
                monster,
                other: player
                    .filter(|(pid, _)| *pid != id)
                    .map(|(_, p)| p)
                    .or_else(|| {
                        let target = world.players.get(&id)?.observing_target?;
                        Some(world.transforms.get(&target)?.position)
                    }),
            };
            let actor = match self.actors.get_mut(&id) {
                Some(actor) if !actor.jumped(&sense, wait) => {
                    actor.advance(&sense, wait);
                    actor
                }
                old => {
                    let mut actor = Actor::first_seen(&mesh.0, id, &sense, dt);
                    if let Some(old) = old {
                        // Moved elsewhere, but still sitting or lying as before.
                        (actor.seat, actor.act) = (old.seat, old.act);
                        actor.settle(&sense, 60.0);
                    }
                    let near_rift = rift.is_some_and(|r| r.distance(tf.position) < 5.0);
                    if started && monster.is_some_and(|m| m.alive) && (self.waiting.remove(&id) || near_rift) {
                        actor.emerged = 0.0;
                    }
                    self.actors.insert(id, actor);
                    self.actors.get_mut(&id).expect("just inserted")
                }
            };
            if let Some(g) = self.asked.remove(&id) {
                actor.begin(g);
                if self.ripped.remove(&id) {
                    actor.mv.gesture = Some((g, g.beat() - 0.08));
                }
            }
            if let Some(push) = self.blows.remove(&id) {
                actor.since_hit = 0.0;
                actor.kick = sense.to_rig(push * Vec3::new(1.0, 0.0, 1.0)).normalize_or(Vec3::NEG_Z);
            }
            actor.mv.carried = self.carried.get(&id).copied();
            self.poses.0.insert(id, actor.pose(&sense, wait));
            if actor.charred() > 0.0 {
                let k = 1.0 - 0.8 * actor.charred();
                self.poses.1.insert(id, actor.looks.tones.iter().map(|t| t * k).collect());
            } else if actor.looks.tones.iter().any(|t| *t != 1.0) {
                self.poses.1.entry(id).or_insert_with(|| actor.looks.tones.clone());
            }
        }
    }

    pub fn poses(&self) -> &ActorPoses {
        &self.poses
    }
}

/// What a frightened person looks at: the tallest thing around, else the open Rift itself.
fn danger(world: &World, act: Activity, from: Vec3, rift: Option<Vec3>) -> Option<Vec3> {
    if !matches!(act, Activity::Stare | Activity::Panic | Activity::Cower | Activity::Fight) {
        return None;
    }
    let reach = if act == Activity::Stare { 90.0 } else { 30.0 };
    let worst = world
        .monsters
        .iter()
        .filter(|(_, m)| m.alive && !m.brain.dormant)
        .filter_map(|(id, m)| {
            let tf = world.transforms.get(id)?;
            let far = tf.position.distance(from);
            let tall = if m.kind == uc_core::MonsterKind::Drone { 0.8 } else { 2.7 } * tf.scale.y;
            // A fighter deals with the nearest one; a watcher cannot take their eyes off the big one.
            let rank = if act == Activity::Stare { far / tall } else { far };
            (far < reach).then_some((rank, tf.position + Vec3::Y * tall))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    worst.map(|(_, p)| p).or(rift.map(|r| r + Vec3::Y * 4.0))
}

/// Size of a body whose poses are written for an adult. Only children are really smaller.
fn unit_of(rig: &CharacterRig, kind: Kind) -> f32 {
    if kind == Kind::Child { rig.pivots[b::HEAD].y / 1.53 } else { 1.0 }
}

/// Everything about one entity that the animator may look at this frame.
struct Sense<'a> {
    rig: &'static CharacterRig,
    tf: Transform3D,
    /// Metres per unit of the adult body that poses are written for.
    size: f32,
    /// Number that decides how this person looks.
    seed: u32,
    ground: &'a Ground,
    act: Activity,
    speaks: bool,
    /// Head of the person to listen to.
    company: Option<Vec3>,
    danger: Option<Vec3>,
    threat: Option<Threat>,
    room: Room,
    velocity: Vec3,
    player: Option<&'a PlayerState>,
    monster: Option<&'a MonsterState>,
    /// Point of interest: the player for others, the observed monster for the player.
    other: Option<Vec3>,
}

impl Sense<'_> {
    /// Height of the floor under a point of rig space, above the entity's own height.
    /// Both are in units of the adult body.
    fn floor(&self, at: Vec3) -> f32 {
        let turn = if self.rig.turned { -1.0 } else { 1.0 };
        let p = self.tf.position + self.tf.rotation * (Vec3::new(at.x * turn, 0.0, at.z * turn) * self.size);
        self.ground.under(p) / self.size
    }

    fn dead(&self) -> bool {
        self.monster.is_some_and(|m| !m.alive) || self.player.is_some_and(|p| p.health <= 0.0)
    }

    /// World direction to rig space (`+Z` forward, `+X` the character's left).
    fn to_rig(&self, v: Vec3) -> Vec3 {
        let l = self.tf.rotation.inverse() * v;
        if self.rig.turned { Vec3::new(-l.x, l.y, -l.z) } else { l }
    }

    fn yaw(&self) -> f32 {
        let f = self.tf.rotation * Vec3::Z;
        f.x.atan2(f.z)
    }

    fn burning(&self) -> bool {
        self.monster.is_some_and(|m| m.burn_timer > 0.0)
    }

    fn alert(&self) -> AlertState {
        self.monster.map_or(AlertState::Calm, |m| m.alert)
    }

    fn staggered(&self) -> bool {
        self.monster
            .is_some_and(|m| m.alive && (m.stagger_timer > 0.0 || m.alert == AlertState::Staggered))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Hero,
    Watchman,
    Guard,
    MarketWoman,
    TramDriver,
    Teenager,
    OldMan,
    Trader,
    /// Office worker, student.
    Citizen,
    Builder,
    Mother,
    Child,
    Jogger,
    Waitress,
    Waiter,
    /// Barista and the hero's friend: always look the same.
    Regular,
    Captain,
    Heavy,
    Medic,
    Drone,
    Stalker,
}

impl Kind {
    fn of(mesh: &str) -> Self {
        match mesh {
            "hero" | "lamplighter" => Kind::Hero,
            "city_guard" => Kind::Guard,
            "market_woman" => Kind::MarketWoman,
            "tram_driver" => Kind::TramDriver,
            "teenager" => Kind::Teenager,
            "old_man" => Kind::OldMan,
            "village_trader" => Kind::Trader,
            "office_worker" | "student_girl" => Kind::Citizen,
            "builder" => Kind::Builder,
            "mother" => Kind::Mother,
            "child" => Kind::Child,
            "jogger_old" => Kind::Jogger,
            "waitress" => Kind::Waitress,
            "waiter" => Kind::Waiter,
            "barista" | "cafe_friend" => Kind::Regular,
            "tailor_captain" => Kind::Captain,
            "tailor_heavy" => Kind::Heavy,
            "quarantine_medic" => Kind::Medic,
            "drone" => Kind::Drone,
            "stalker" => Kind::Stalker,
            _ => Kind::Watchman,
        }
    }

    /// Whether many people share this mesh and should not look like clones.
    fn is_crowd(self) -> bool {
        matches!(
            self,
            Kind::Guard | Kind::MarketWoman | Kind::TramDriver | Kind::Teenager | Kind::OldMan | Kind::Trader
                | Kind::Citizen | Kind::Builder | Kind::Mother | Kind::Child | Kind::Waitress | Kind::Waiter | Kind::Heavy
        )
    }

    fn leans_on_pole(self) -> bool {
        matches!(self, Kind::OldMan | Kind::Captain | Kind::Heavy)
    }

    fn is_monster(self) -> bool {
        matches!(self, Kind::Drone | Kind::Stalker)
    }

    fn gait(self) -> Gait {
        match self {
            Kind::Stalker => Gait { cycle: [0.90, 0.62], stance: 1.20, lift: [0.20, 0.025], sag: 0.05 },
            Kind::Drone => Gait { cycle: [0.35, 0.24], stance: 0.38, lift: [0.05, 0.012], sag: 0.03 },
            Kind::Heavy => Gait { cycle: [0.55, 0.40], stance: 0.66, lift: [0.05, 0.020], sag: 0.02 },
            Kind::OldMan => Gait { cycle: [0.42, 0.40], stance: 0.50, lift: [0.035, 0.020], sag: 0.035 },
            _ => Gait { cycle: [0.55, 0.46], stance: 0.72, lift: [0.055, 0.026], sag: 0.018 },
        }
    }
}

/// Step proportions in metres.
#[derive(Clone, Copy)]
struct Gait {
    /// Distance covered by a full left-right cycle: `a + b * speed`.
    cycle: [f32; 2],
    /// Longest ground contact the legs can reach.
    stance: f32,
    /// Foot clearance: `a + b * speed`.
    lift: [f32; 2],
    /// Slight knee bend while standing.
    sag: f32,
}

impl Gait {
    fn cycle(&self, speed: f32) -> f32 {
        self.cycle[0] + self.cycle[1] * speed
    }

    /// Fraction of the cycle a foot stays planted. Falls below one half when running.
    fn duty(&self, speed: f32) -> f32 {
        (self.stance / self.cycle(speed)).clamp(0.24, 0.62)
    }
}

/// Damped spring for cloth, lantern and recoil.
#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    x: f32,
    v: f32,
}

impl Spring {
    fn step(&mut self, target: f32, stiffness: f32, damping: f32, dt: f32) {
        let n = (dt * 240.0).ceil().clamp(1.0, 240.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            self.v += (stiffness * (target - self.x) - damping * self.v) * h;
            self.x += self.v * h;
        }
    }
}

fn approach(x: &mut f32, target: f32, tau: f32, dt: f32) {
    *x += (target - *x) * (1.0 - (-dt / tau).exp());
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, z: f32, t: f32) -> f32 {
    a + (z - a) * t
}

fn wrap_angle(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

fn hash(i: i64, seed: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 13;
    h = h.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth interpolation through `(time, value)` keys.
fn keys(t: f32, k: &[(f32, f32)]) -> f32 {
    let mut out = k[0].1;
    for w in k.windows(2) {
        if t >= w[0].0 {
            out = mix(w[0].1, w[1].1, smooth(w[0].0, w[1].0, t));
        }
    }
    out
}

const NEVER: f32 = 1.0e3;
/// The simulation parks monsters that are not in play far below the floor.
const OUT_OF_PLAY_Y: f32 = -10.0;
/// `MonsterBrain::attack_recovery` right after a swing lands or misses.
const ATTACK_RECOVERY_S: f32 = 0.4;
/// Share of the wind-up after which the raised limbs come down. They arrive exactly at its end.
const SWING_FROM: f32 = 0.78;
/// A body lies this long, then sinks into ash before the simulation clears it at 2.5 s.
const CRUMBLE: [f32; 2] = [1.75, 2.42];
/// Must match the melee cooldown set by the simulation; only used for a first still picture.
const STRIKE_COOLDOWN: f32 = 0.65;

/// Smoothed motion state of one entity.
#[derive(Clone, Debug)]
struct Actor {
    mesh: String,
    kind: Kind,
    seed: u32,
    clock: f64,
    last: Transform3D,
    velocity: Vec3,
    /// Gait position in cycles, wrapped to [0, 1).
    phase: f32,
    turn_rate: f32,
    crouch: f32,
    tired: f32,
    look: [f32; 2],
    /// Weights in [0, 1].
    interest: f32,
    wary: f32,
    hunting: f32,
    searching: f32,
    stagger: f32,
    /// Attack: limbs raised, limbs brought down, height of a pounce.
    raised: f32,
    blow: f32,
    hop: f32,
    /// Frozen, staring at what it has just noticed.
    stare: f32,
    /// Held by the Tailors' thread.
    bound: f32,
    twist: Spring,
    flinch: Spring,
    drag: Spring,
    sway: Spring,
    lantern: [Spring; 2],
    since_strike: f32,
    since_death: f32,
    since_stagger: f32,
    strike_cooldown: f32,
    health: f32,
    looks: Looks,
    act: Activity,
    /// Weight of every activity; they always add up to one.
    acts: [f32; acts::ACTS],
    seat: bool,
    seated: f32,
    /// Seconds into a fall, running back while getting up.
    fallen: f32,
    speaking: f32,
    /// How much somebody else has this person's eye.
    attention: f32,
    since_shock: f32,
    aim: [f32; 2],
    gaze: [f32; 2],
    holding: [Option<Item>; 2],
    /// Seconds since the monster came out of a Rift.
    emerged: f32,
    since_hit: f32,
    /// Direction of the last blow in rig space.
    kick: Vec3,
    burning: f32,
    burnt: bool,
    /// Time that has passed since the last pose.
    pending: f32,
    mv: Motion,
    /// Floor under the body above the entity's own height.
    footing: f32,
}

impl Actor {
    fn blank(mesh: &str, id: EntityId, tf: Transform3D) -> Self {
        Self {
            mesh: mesh.to_owned(),
            kind: Kind::of(mesh),
            seed: id.index,
            clock: hash(id.index as i64, 5) as f64 * 40.0,
            last: tf,
            velocity: Vec3::ZERO,
            phase: hash(id.index as i64, 9),
            turn_rate: 0.0,
            crouch: 0.0,
            tired: 0.0,
            look: [0.0; 2],
            interest: 0.0,
            wary: 0.0,
            hunting: 0.0,
            searching: 0.0,
            stagger: 0.0,
            raised: 0.0,
            blow: 0.0,
            hop: 0.0,
            stare: 0.0,
            bound: 0.0,
            twist: Spring::default(),
            flinch: Spring::default(),
            drag: Spring::default(),
            sway: Spring::default(),
            lantern: [Spring::default(); 2],
            since_strike: NEVER,
            since_death: NEVER,
            since_stagger: NEVER,
            strike_cooldown: 0.0,
            health: 0.0,
            looks: Looks::default(),
            act: Activity::Free,
            acts: std::array::from_fn(|i| if i == 0 { 1.0 } else { 0.0 }),
            seat: false,
            seated: 0.0,
            fallen: 0.0,
            speaking: 0.0,
            attention: 0.0,
            since_shock: NEVER,
            aim: [0.0; 2],
            gaze: [0.0; 2],
            holding: [None; 2],
            emerged: NEVER,
            since_hit: NEVER,
            kick: Vec3::NEG_Z,
            burning: 0.0,
            burnt: false,
            // Spreads the work: distant bodies do not all move in the same frame.
            pending: hash(id.index as i64, 13) / 14.0,
            mv: Motion::default(),
            footing: 0.0,
        }
    }

    /// Settled state for an entity that was not animated on the previous frame.
    fn first_seen(mesh: &str, id: EntityId, s: &Sense, time: f32) -> Self {
        let mut a = Self::blank(mesh, id, s.tf);
        a.clock += time as f64;
        a.looks = Looks::new(s.rig, a.kind, s.seed);
        a.note(s.act);
        a.since_shock = NEVER;
        a.flinch = Spring::default();
        a.pick_items();
        a.velocity = Vec3::new(s.velocity.x, 0.0, s.velocity.z) / s.size;
        let speed = a.velocity.length();
        a.phase = (a.phase + speed * time / a.kind.gait().cycle(speed)).fract();
        a.remember(s);
        a.health = s.player.map(|p| p.health).or(s.monster.map(|m| m.hp)).unwrap_or(0.0);
        if a.strike_cooldown > 0.0 {
            a.since_strike = (STRIKE_COOLDOWN - a.strike_cooldown).max(0.0);
        }
        if s.dead() {
            a.since_death = s.monster.map_or(NEVER, |m| m.brain.dead_for);
            a.burnt = s.burning();
        }
        // Long enough for every weight and spring to settle, without moving time or gait.
        let (clock, phase) = (a.clock, a.phase);
        a.settle(s, 60.0);
        a.clock = clock;
        a.phase = phase;
        for spring in [&mut a.twist, &mut a.flinch, &mut a.drag, &mut a.sway] {
            spring.v = 0.0;
        }
        a
    }

    fn remember(&mut self, s: &Sense) {
        self.last = s.tf;
        self.strike_cooldown = s.player.map_or(0.0, |p| p.strike_cooldown);
    }

    /// Whether the entity was teleported or brought back to life, so old motion is meaningless.
    fn jumped(&self, s: &Sense, dt: f32) -> bool {
        match (self.since_death < NEVER, s.dead()) {
            (true, true) | (false, true) => false,
            (true, false) => true,
            (false, false) => s.tf.position.distance(self.last.position) > 1.5 + 14.0 * dt,
        }
    }

    fn advance(&mut self, s: &Sense, dt: f32) {
        if dt < 1.0e-6 {
            return;
        }
        self.clock += dt as f64;
        if s.dead() {
            if self.since_death >= NEVER {
                self.since_death = 0.0;
                self.burnt = self.burning > 0.3 || s.burning();
            } else {
                self.since_death += dt;
            }
            self.settle(s, dt);
            return;
        }

        // Speed comes from real displacement, so feet always agree with the ground.
        // Small bodies take more steps: everything below is measured in body sizes.
        let mut moved = (s.tf.position - self.last.position) / s.size;
        moved.y = 0.0;
        let before = self.velocity;
        let k = 1.0 - (-dt / 0.07).exp();
        self.velocity += (moved / dt - self.velocity) * k;
        let accel = s.to_rig(self.velocity - before);

        let turned = {
            let f = self.last.rotation * Vec3::Z;
            wrap_angle(s.yaw() - f.x.atan2(f.z))
        };
        approach(&mut self.turn_rate, turned / dt, 0.10, dt);

        let speed = self.velocity.length();
        let turn_steps = turned.abs() * self.kind.gait().cycle[0] * 0.45;
        self.phase = (self.phase + (moved.length() + turn_steps) / self.kind.gait().cycle(speed))
            .rem_euclid(1.0);

        // Loose things lag behind the body.
        self.twist.x = (self.twist.x - turned * 0.55).clamp(-0.55, 0.55);
        self.lantern[0].v += accel.z * 0.9;
        self.lantern[1].v += -accel.x * 0.9;
        self.drag.v += accel.z * 0.35;
        self.sway.v += -accel.x * 0.35 + turned * 1.2;
        self.feel_push(accel, dt);

        let events = (
            s.player.map_or(0.0, |p| p.strike_cooldown),
            s.player.map(|p| p.health).or(s.monster.map(|m| m.hp)).unwrap_or(0.0),
        );
        self.since_strike += dt;
        self.since_stagger += dt;
        self.since_shock = (self.since_shock + dt).min(NEVER);
        self.since_hit = (self.since_hit + dt).min(NEVER);
        self.emerged = (self.emerged + dt).min(NEVER);
        if events.0 > self.strike_cooldown + 0.05 {
            self.since_strike = 0.0;
        }
        if s.staggered() && self.stagger < 0.05 && self.since_stagger > 0.5 {
            self.since_stagger = 0.0;
            self.flinch.v -= 7.0;
        }
        // Burning takes a little every tick; only real blows cause a flinch.
        if self.health - events.1 > 4.0 {
            self.flinch.v -= 4.5;
            self.since_hit = 0.0;
            let push = s.monster.map_or(Vec3::ZERO, |m| m.brain.knockback);
            // The hero is pushed away from whoever is closest.
            let push = s.threat.map_or(push, |t| s.tf.position - t.at);
            self.kick = s.to_rig(push * Vec3::new(1.0, 0.0, 1.0)).normalize_or(Vec3::NEG_Z);
        }
        self.health = events.1;
        self.settle(s, dt);
        self.remember(s);
    }

    /// Moves every smoothed value towards what the current state asks for.
    fn settle(&mut self, s: &Sense, dt: f32) {
        let on = |c: bool| if c { 1.0 } else { 0.0 };
        let alert = s.alert();
        let local = s.to_rig(self.velocity);

        approach(&mut self.crouch, on(s.player.is_some_and(|p| p.crouching)), 0.09, dt);
        let stamina = s.player.map_or(1.0, |p| p.stamina / p.max_stamina.max(1.0));
        approach(&mut self.tired, 1.0 - smooth(0.05, 0.55, stamina), 0.8, dt);
        approach(&mut self.wary, on(alert == AlertState::Suspicious), 0.12, dt);
        approach(&mut self.searching, on(alert == AlertState::Searching), 0.25, dt);
        approach(&mut self.hunting, on(alert == AlertState::Chasing), 0.16, dt);
        let tau = if s.staggered() { 0.05 } else { 0.28 };
        approach(&mut self.stagger, on(s.staggered()), tau, dt);

        let brain = s.monster.filter(|m| m.alive).map(|m| m.brain).unwrap_or_default();
        let startled = brain.reaction > 0.0;
        approach(&mut self.stare, on(startled), if startled { 0.03 } else { 0.14 }, dt);
        approach(&mut self.bound, on(brain.pinned), 0.12, dt);

        // Look at whatever matters, but only as far as a neck turns.
        let eye_level = if self.kind == Kind::Stalker {
            1.5
        } else if s.monster.is_some() {
            0.0
        } else {
            (if self.seat { 1.2 } else { 1.6 }) * s.size
        };
        // Points on the floor stand for people of the same height; the rest have their real height.
        let person = |p: Vec3| p + Vec3::Y * if s.monster.is_some() { 0.0 } else { eye_level };
        let focus = match (s.monster, s.player) {
            (None, _) if s.danger.is_some() => s.danger,
            (None, _) if s.company.is_some() => s.company,
            (Some(_), _) if brain.pinned => s.other,
            (Some(m), _) if startled => m.last_known_pos.or(s.other),
            (Some(m), _) => match alert {
                AlertState::Suspicious | AlertState::Searching => m.last_known_pos,
                AlertState::Chasing => s.other.or(m.last_known_pos),
                _ => None,
            },
            (None, Some(_)) => s.other.map(person),
            _ => s.other.filter(|p| p.distance(s.tf.position) < 7.0).map(person),
        };
        let mut aim = [0.0, s.player.map_or(0.0, |p| -p.pitch * 0.45)];
        let mut seen = 0.0;
        if let Some(p) = focus {
            let d = s.to_rig(p - s.tf.position);
            let yaw = d.x.atan2(d.z);
            let flat = (d.x * d.x + d.z * d.z).sqrt();
            // Past the shoulder the head gives up instead of flipping sides.
            let reach = 1.0 - smooth(1.9, 2.5, yaw.abs());
            if flat > 0.3 {
                aim[0] = yaw.clamp(-1.15, 1.15) * reach;
                aim[1] = ((eye_level - d.y) / flat.max(0.8)).atan().clamp(-0.4, 0.6) * reach;
                seen = reach;
            }
        }
        let tau = match s.monster {
            Some(_) if startled => 0.035,
            Some(_) => 0.10,
            None => 0.28,
        };
        self.aim = aim;
        approach(&mut self.attention, if s.company.or(s.danger).is_some() { seen } else { 0.0 }, 0.25, dt);
        approach(&mut self.look[0], aim[0], tau, dt);
        approach(&mut self.look[1], aim[1], tau, dt);
        let near = s.other.map_or(NEVER, |p| p.distance(s.tf.position));
        approach(&mut self.interest, seen * (1.0 - smooth(3.0, 5.0, near)), 0.5, dt);

        // The swing follows the simulation's own countdown, so it lands on the very tick that hurts.
        if brain.attack_windup > 0.0 {
            let q = 1.0 - (brain.attack_windup / brain.attack_windup_total.max(brain.attack_windup)).clamp(0.0, 1.0);
            let swing = ((q - SWING_FROM) / (1.0 - SWING_FROM)).clamp(0.0, 1.0);
            // Slow start, sudden end. Whatever is left of an earlier swing keeps fading.
            approach(&mut self.blow, 0.0, 0.06, dt);
            self.blow = self.blow.max(swing * swing);
            self.raised = smooth(0.0, 0.50, q) * (1.0 - self.blow);
            self.hop = keys(swing, &[(0.0, 0.0), (0.6, 1.0), (1.0, 0.45)]);
        } else if brain.attack_recovery > 0.0 {
            let done = 1.0 - (brain.attack_recovery / ATTACK_RECOVERY_S).clamp(0.0, 1.0);
            self.raised = 0.0;
            self.blow = 1.0 - smooth(0.30, 1.0, done);
            self.hop = 0.45 * (1.0 - smooth(0.0, 0.25, done));
        } else {
            // Interrupted, or done.
            for x in [&mut self.raised, &mut self.blow, &mut self.hop] {
                approach(x, 0.0, 0.07, dt);
            }
        }

        // The body rides on the average of the floor around it and the feet find their own step.
        let ahead = if local.length() > 0.3 { local.normalize() * 0.30 } else { Vec3::Z * 0.10 };
        let floor = [-1.0, 0.0, 1.0].map(|k| s.floor(ahead * k)).into_iter().sum::<f32>() / 3.0;
        approach(&mut self.footing, floor, 0.06, dt);
        self.settle_acts(s, dt);
        self.settle_motion(s, dt);
        self.twist.step(0.0, 90.0, 13.0, dt.min(4.0));
        self.flinch.step(0.0, 120.0, 13.0, dt.min(4.0));
        self.drag.step((local.z * 0.075).clamp(-0.25, 0.55), 110.0, 10.0, dt.min(4.0));
        self.sway.step((-local.x * 0.06).clamp(-0.3, 0.3), 110.0, 10.0, dt.min(4.0));
        // The fist that carries it moves with every stride and the lantern comes after.
        let pace = smooth(1.0, 6.0, local.length());
        let beat = TAU * self.phase;
        let (pull, roll) = (0.34 * pace * beat.cos(), 0.20 * pace * beat.sin());
        self.lantern[0].step((local.z * 0.05).clamp(-0.2, 0.32) + pull, 75.0, 3.4, dt.min(4.0));
        self.lantern[1].step((-local.x * 0.05).clamp(-0.2, 0.2) + roll, 75.0, 3.4, dt.min(4.0));
    }

    /// Slow drift in about [-1, 1].
    fn drift(&self, rate: f64, salt: f32) -> f32 {
        let t = self.clock * rate;
        let s = salt as f64 * 1.7;
        (0.6 * (t * 1.0 + s).sin() + 0.4 * (t * 1.73 + s * 2.3).sin()) as f32
    }

    /// Insect-like snaps: jumps to a new value, then holds still. In [-1, 1].
    fn twitch(&self, rate: f64, salt: u32) -> f32 {
        let x = self.clock * rate + hash(salt as i64, self.seed) as f64;
        let i = x.floor();
        let f = (x - i) as f32;
        let at = |k: i64| hash(k, self.seed.wrapping_mul(31).wrapping_add(salt)) * 2.0 - 1.0;
        mix(at(i as i64), at(i as i64 + 1), smooth(0.0, 0.22, f))
    }

    /// Rises to 1 for part of every period, for occasional gestures.
    fn now_and_then(&self, period: f64, share: f32, salt: u32) -> f32 {
        let x = self.clock / period + hash(salt as i64, self.seed ^ 77) as f64;
        let f = (x - x.floor()) as f32;
        smooth(0.0, 0.25 * share, f) * (1.0 - smooth(0.75 * share, share, f))
    }

    fn pose(&mut self, s: &Sense, dt: f32) -> Vec<Mat4> {
        let mut p = Pose::rest(s.rig, self.kind);
        let walk = self.stride(s, &mut p);
        p.footing = self.footing;
        match self.kind {
            Kind::Hero => self.pose_hero(s, &mut p, walk),
            Kind::Stalker => self.pose_stalker(&mut p, walk),
            Kind::Drone => self.pose_drone(&mut p, walk),
            _ => {
                self.pose_townsfolk(&mut p, walk);
                self.pose_small_habits(&mut p, walk);
                if self.holding == [None; 2] && !self.kind.leans_on_pole() && self.kind != Kind::Watchman {
                    self.pose_runner(&mut p, s.to_rig(self.velocity).z);
                }
            }
        }
        if self.kind.is_monster() {
            self.pose_hit(&mut p);
            self.pose_burning(&mut p);
            if self.emerged < 4.3 {
                self.pose_emerge(&mut p);
            }
        }
        self.pose_inertia(&mut p, walk);
        if !self.kind.is_monster() && (self.w(Activity::Free) < 0.997 || self.seated > 0.0 || self.fallen > 0.0) {
            p = self.act_out(s, p, walk);
        }
        if self.kind.is_monster() {
            self.pose_prowl(&mut p, walk);
        } else {
            self.pose_nerves(s, &mut p, walk * (1.0 - self.seated));
            self.pose_gesture(&mut p);
        }
        if self.since_death < NEVER || s.dead() {
            self.pose_fall(&mut p, self.since_death);
            if self.burnt {
                self.pose_charred(&mut p, self.since_death);
            }
        }
        if !self.kind.is_monster() {
            self.ease_arms(&mut p, dt);
        }
        let mut bones = p.solve(self);
        if self.kind == Kind::Hero {
            self.steady_blade(s, &mut bones[b::PROP[0]], dt);
        }
        if !self.kind.is_monster() {
            self.mv.arms.last = Some([0, 1].map(|i| ArmPose::read(s.rig, &bones, i, p.hand_turn[i])));
        }
        self.to_submeshes(s, bones)
    }

    /// Taking, dropping or letting go of a thing changes an arm at once. The arm starts from
    /// where it was and eases over.
    fn ease_arms(&mut self, p: &mut Pose, dt: f32) {
        let now = (self.act, self.in_hands(), p.planted.is_some());
        let arms = &mut self.mv.arms;
        if arms.doing.is_some_and(|d| d != now) && arms.last.is_some() {
            (arms.from, arms.since) = (arms.last, 0.0);
        }
        arms.doing = Some(now);
        arms.since += dt;
        let w = 1.0 - smooth(0.0, 0.42, arms.since);
        if let (Some(from), true) = (arms.from, w > 0.0) {
            for i in 0..2 {
                p.hand_turn[i] = p.hand_turn[i].slerp(from[i].turn, w);
            }
            p.late = Some((from, w));
        }
    }

    /// Between hand and belt the blade turns no faster than a wrist can, whichever way is shorter.
    fn steady_blade(&mut self, s: &Sense, blade: &mut Mat4, dt: f32) {
        let pivot = s.rig.pivots[b::PROP[0]];
        let (scale, mut turn, _) = blade.to_scale_rotation_translation();
        let moving = (0.01..0.99).contains(&self.mv.stow[0]);
        if let Some((last, late)) = self.mv.blade
            && (moving || late)
        {
            let gap = last.angle_between(turn);
            let most = 13.0 * dt;
            let behind = gap > most;
            if behind {
                turn = last.slerp(turn, most / gap);
                let at = blade.transform_point3(pivot);
                *blade = Mat4::from_scale_rotation_translation(scale, turn, at) * Mat4::from_translation(-pivot);
            }
            self.mv.blade = Some((turn, behind));
        } else {
            self.mv.blade = Some((turn, false));
        }
    }

    /// How far a burnt body has turned to coal.
    fn charred(&self) -> f32 {
        if self.burnt && self.since_death < NEVER { smooth(0.0, 1.0, self.since_death) } else { 0.0 }
    }

    /// Places the feet for the current gait phase. Returns how strongly the actor is walking.
    fn stride(&self, s: &Sense, p: &mut Pose) -> f32 {
        let gait = self.kind.gait();
        let local = s.to_rig(self.velocity);
        let speed = local.length();
        let walk = smooth(0.12, 0.9, speed);
        let turning = smooth(0.8, 3.0, self.turn_rate.abs()) * (1.0 - walk);
        let step = walk.max(turning * 0.6);
        let dir = if speed > 1.0e-3 { local / speed } else { Vec3::Z };

        // Hips face the way of travel, or directly away from it when backing up.
        let mut heading = dir.x.atan2(dir.z);
        let backwards = heading.abs() > PI * 0.5 + 0.2;
        if backwards {
            heading = wrap_angle(heading + PI);
        }
        let hips = heading.clamp(-0.75, 0.75) * walk * if self.kind == Kind::Drone { 0.4 } else { 0.7 };

        let duty = gait.duty(speed);
        let travel = gait.cycle(speed) * duty * walk;
        let run = 1.0 - smooth(0.34, 0.55, duty);
        let lift = (gait.lift[0] + gait.lift[1] * speed) * mix(1.0, 0.8, self.crouch);
        for i in 0..2 {
            let ph = (self.phase + 0.5 * i as f32).fract();
            let roll = if backwards { 0.35 } else { 1.0 };
            let toe_off = (0.45 + 0.45 * run) * roll;
            let heel_down = (-0.28 + 0.18 * run) * roll;
            let (along, height, pitch) = if ph < duty {
                let t = ph / duty;
                let pitch = heel_down * (1.0 - smooth(0.0, 0.18, t)) + toe_off * smooth(0.55, 1.0, t);
                (0.5 - t, 0.0, pitch)
            } else {
                let t = (ph - duty) / (1.0 - duty);
                let ease = t * t * (3.0 - 2.0 * t);
                let arc = (PI * t.powf(0.8)).sin();
                let kick = toe_off * (1.0 - smooth(0.25, 0.8, t)) + heel_down * smooth(0.5, 1.0, t);
                let calm = (ease - 0.5, lift * arc * (1.0 + 0.9 * run * (1.0 - t)), kick);
                let bound = run * dir.z.max(0.0) * walk;
                if bound > 0.0 && travel > 0.01 && !self.kind.is_monster() {
                    let (z, y, bend) = moves::running_leg(t, travel * 0.5, moves::sprint_of(speed) * (1.0 - 0.45 * self.tired));
                    (mix(calm.0, z / travel, bound), mix(calm.1, y, bound), mix(calm.2, bend, bound))
                } else {
                    calm
                }
            };
            let foot = &mut p.feet[i];
            // Narrower track while walking, wider and staggered while crouching.
            foot.at.x *= 1.0 - 0.25 * walk + 0.35 * self.crouch;
            let stagger = [0.13, -0.15][i] * self.crouch * (1.0 - walk);
            foot.at = Quat::from_rotation_y(hips) * (foot.at + Vec3::Z * stagger) + dir * along * travel;
            foot.pitch = pitch * walk + if stagger < 0.0 { 0.45 * self.crouch * (1.0 - walk) } else { 0.0 };
            foot.yaw += hips;
            foot.lift = height * step;
            // In the air a foot goes from the step it left to the step it will land on.
            p.ground[i] = if ph < duty || step < 0.05 || self.kind == Kind::Drone {
                s.floor(foot.at)
            } else {
                let t = (ph - duty) / (1.0 - duty);
                let flight = gait.cycle(speed) * (1.0 - duty) * walk;
                let spot = foot.at - dir * along * travel;
                let from = s.floor(spot - dir * (0.5 * travel + t * flight));
                let to = s.floor(spot + dir * (0.5 * travel + (1.0 - t) * flight));
                // Up early, down late, so toes clear the edge.
                mix(from, to, if to > from { smooth(0.0, 0.38, t) } else { smooth(0.55, 1.0, t) })
            };
        }
        let swing = (TAU * self.phase).cos() * walk;
        p.hips = Quat::from_rotation_y(hips - 0.10 * swing);
        p.torso = Quat::from_rotation_y(-hips * 0.85 + 0.17 * swing + self.twist.x);
        // Weight shifts over the planted foot; running adds a hop between contacts.
        p.shift.x += 0.022 * (TAU * (self.phase - duty * 0.5)).cos() * walk * (1.0 - run * 0.5);
        p.shift.y -= gait.sag + 0.02 * walk + 0.05 * run * walk;
        let spring = 0.045 + 0.022 * moves::sprint_of(speed) * if self.kind.is_monster() { 0.0 } else { 1.0 };
        p.shift.y += spring * run * walk * (TAU * 2.0 * (self.phase - duty * 0.5) + PI).cos();
        p.swing = swing;
        p.run = run * walk;
        walk
    }

    fn pose_hero(&self, s: &Sense, p: &mut Pose, walk: f32) {
        let breath = self.mv.lungs.sin() as f32 * mix(1.0, 2.6, self.tired);
        let c = self.crouch;
        let forward = s.to_rig(self.velocity).z;
        p.shift.y -= 0.40 * c;
        p.shift.z -= 0.06 * c;
        let lean = 0.03 + 0.014 * forward.clamp(-2.0, 3.0) + 0.62 * c + 0.10 * self.tired;
        p.bend_torso(lean + 0.012 * breath + self.flinch.x * 0.5, 0.0, 0.0);
        p.look(self.look[0], self.look[1] - lean * 0.75, 0.02 * self.drift(0.5, 1.0));

        // Right hand keeps the lantern out in front; the left carries the billhook low.
        p.hands[1] = Vec3::new(-0.275 - 0.015 * p.swing, 1.045 + 0.006 * breath, 0.255 + 0.035 * p.swing);
        p.hands[1] += Vec3::new(-0.02, 0.10, 0.03) * c;
        p.elbows[1] = Vec3::new(-0.45, -0.3, -1.0);
        let low = Vec3::new(0.285, 0.885 + 0.006 * breath, 0.055 - 0.19 * p.swing);
        let pump = Vec3::new(0.245, 1.05 - 0.06 * p.swing, 0.14 - 0.26 * p.swing);
        p.hands[0] = low.lerp(pump, (0.35 * walk + 0.65 * p.run).min(1.0)) + Vec3::new(0.03, 0.10, 0.10) * c;
        p.hand_turn[0] = Quat::from_rotation_x(0.25);

        self.pose_runner(p, forward);

        self.pose_hero_idle(p, walk);

        // Strike: short wind-up over the shoulder, fast diagonal cut, slow recovery.
        let t = self.since_strike;
        if t < 0.56 {
            let w = keys(t, &[(0.0, 0.0), (0.07, 1.0), (0.30, 1.0), (0.56, 0.0)]);
            let k = |x: [f32; 3]| keys(t, &[(0.0, x[0]), (0.08, x[0]), (0.17, x[1]), (0.27, x[2])]);
            let hand = Vec3::new(k([0.36, 0.06, -0.20]), k([1.62, 1.22, 0.98]), k([-0.06, 0.50, 0.34]));
            p.hands[0] = p.hands[0].lerp(hand, w);
            p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, 0.1, -0.5), w);
            p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_x(k([-0.7, 0.35, 0.8])), w);
            p.bend_torso(w * k([-0.10, 0.20, 0.24]), w * k([0.55, -0.42, -0.62]), 0.0);
            p.shift.z += w * k([-0.05, 0.12, 0.10]);
            p.shift.y -= w * k([0.0, 0.05, 0.06]);
            p.look(-w * k([0.40, -0.32, -0.45]), 0.0, 0.0);
            // The blow starts in the hips and ends on the front foot.
            p.hips = Quat::from_rotation_y(w * k([0.28, -0.22, -0.34])) * p.hips;
            let still = 1.0 - walk;
            p.feet[0].at.z += 0.24 * w * k([-0.2, 1.0, 1.0]) * still;
            p.feet[0].lift += 0.07 * (PI * smooth(0.04, 0.17, t)).sin() * still;
            p.feet[1].at.z -= 0.14 * w * still;
            p.feet[1].pitch += 0.50 * w * k([0.0, 0.8, 1.0]) * still;
            p.hands[1] += w * Vec3::new(-0.06, k([0.02, 0.06, 0.03]), k([0.10, -0.14, -0.20]));
        }
    }

    fn pose_townsfolk(&self, p: &mut Pose, walk: f32) {
        let breath = self.mv.lungs.sin() as f32;
        let still = 1.0 - walk;
        // Weight wanders from leg to leg.
        let lean = self.drift(0.33, 2.0) * still;
        p.shift.x += 0.022 * lean;
        p.hips *= Quat::from_rotation_z(-0.035 * lean);
        p.bend_torso(0.02 + 0.012 * breath + self.flinch.x * 0.5, 0.05 * self.drift(0.21, 3.0) + 0.18 * self.look[0], 0.045 * lean);
        let scan = (1.0 - self.interest) * still;
        p.look(
            self.look[0] * 0.8 + 0.35 * scan * self.drift(0.27, 4.0),
            self.look[1] + 0.05 * self.drift(0.4, 5.0),
            0.05 * self.drift(0.3, 6.0),
        );
        p.hands[0].z -= 0.18 * p.swing;
        p.hands[1].z += 0.18 * p.swing;
        p.hands[0].y += 0.004 * breath;
        p.hands[1].y += 0.004 * breath;
        // Talking hands when the player stands close, a private habit otherwise.
        let talk = self.now_and_then(5.5, 0.50, 1) * self.interest * still;
        let habit = self.now_and_then(11.0, 0.32, 2) * (1.0 - self.interest) * still;
        let beat = (self.clock * 5.2).sin() as f32;
        let reach = |p: &mut Pose, i: usize, to: Vec3, w: f32| p.hands[i] = p.hands[i].lerp(to, w);
        match self.kind {
            Kind::Watchman => {
                // Both hands on the slung carbine.
                p.hands = [Vec3::new(0.215, 1.055, 0.225), Vec3::new(-0.115, 1.185, 0.150)];
                p.elbows = [Vec3::new(1.0, -0.3, -0.7), Vec3::new(-1.0, -0.2, -0.7)];
                reach(p, 0, Vec3::new(0.24, 1.18 + 0.02 * beat, 0.34), talk);
                // Bends to the shoulder radio and listens, eyes on the street.
                reach(p, 0, Vec3::new(0.175, 1.315, 0.225), habit);
                p.look(0.30 * habit * self.drift(1.1, 8.0), 0.12 * habit, -0.24 * habit);
            }
            Kind::Guard => {
                // Thumbs behind the vest while standing.
                p.hands[0] = Vec3::new(0.125, 1.165 + 0.004 * breath, 0.205).lerp(p.hands[0], walk);
                p.hands[1] = Vec3::new(-0.125, 1.155 + 0.004 * breath, 0.205).lerp(p.hands[1], walk);
                p.elbows = [Vec3::new(1.0, -0.4, -0.5), Vec3::new(-1.0, -0.4, -0.5)];
                reach(p, 1, Vec3::new(-0.27, 1.17 + 0.03 * beat, 0.34), talk);
                reach(p, 0, Vec3::new(0.175, 1.315, 0.215), habit);
                p.look(0.30 * habit * self.drift(1.1, 8.0), 0.12 * habit, -0.24 * habit);
            }
            Kind::MarketWoman => {
                // Hands folded over the apron.
                p.hands[0] = Vec3::new(0.055, 1.000, 0.205).lerp(p.hands[0], walk);
                p.hands[1] = Vec3::new(-0.055, 1.015, 0.225).lerp(p.hands[1], walk);
                p.elbows = [Vec3::new(1.0, -0.4, -0.6), Vec3::new(-1.0, -0.4, -0.6)];
                reach(p, 0, Vec3::new(0.26, 1.13 - 0.03 * beat, 0.32), talk);
                reach(p, 1, Vec3::new(-0.27, 1.13 + 0.03 * beat, 0.32), talk);
                // Pulls the kerchief straight.
                let knot = p.at_face(Vec3::new(-0.125, 1.500, 0.135));
                reach(p, 1, knot, habit);
            }
            Kind::TramDriver => {
                // One hand on the bag.
                p.hands[1] = Vec3::new(-0.265, 0.985, 0.080).lerp(p.hands[1], walk * 0.6);
                reach(p, 0, Vec3::new(0.25, 1.17 + 0.03 * beat, 0.33), talk);
                // Checks the time.
                reach(p, 0, Vec3::new(0.030, 1.230, 0.300), habit);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, -0.2, 0.0), habit);
                p.look(0.10 * habit, 0.42 * habit, 0.0);
            }
            Kind::Teenager => {
                // Slouches with both hands in the jacket.
                p.bend_torso(0.07, 0.0, 0.0);
                p.look(0.0, -0.06, 0.05);
                p.hands[0] = Vec3::new(0.150, 0.985, 0.135).lerp(p.hands[0], walk * 0.35);
                p.hands[1] = Vec3::new(-0.150, 0.985, 0.135).lerp(p.hands[1], walk * 0.35);
                p.elbows = [Vec3::new(1.0, 0.0, -0.9), Vec3::new(-1.0, 0.0, -0.9)];
                let shrug = 0.04 * beat.max(0.0);
                reach(p, 0, Vec3::new(0.27, 1.08 + shrug, 0.26), talk);
                reach(p, 1, Vec3::new(-0.27, 1.08 + shrug, 0.26), talk);
                // Watches the sky.
                p.look(0.25 * habit * self.drift(0.9, 8.0), -0.42 * habit, 0.0);
            }
            Kind::OldMan => {
                p.planted = Some(0.865);
                p.bend_torso(0.20, 0.0, 0.0);
                p.look(0.0, -0.16, 0.0);
                p.shift.z -= 0.02;
                let shake = 0.004 * (self.clock * 21.0).sin() as f32;
                reach(p, 0, Vec3::new(0.24, 1.14 + 0.03 * beat + shake, 0.30), talk);
                // Rests the free hand on an aching back.
                reach(p, 0, Vec3::new(0.150, 1.010, -0.150), habit);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, 0.0, -0.5), habit);
                p.bend_torso(-0.10 * habit, 0.0, 0.0);
            }
            Kind::Trader => {
                // Thumb under the strap of the sack.
                p.hands[1] = Vec3::new(-0.110, 1.250, 0.215).lerp(p.hands[1], walk * 0.3);
                p.elbows[1] = Vec3::new(-1.0, -0.7, -0.2);
                reach(p, 0, Vec3::new(0.30, 1.16 + 0.04 * beat, 0.34), talk);
                // Stills a bell on the chest and listens.
                reach(p, 0, Vec3::new(0.125, 1.270, 0.205), habit);
                p.look(0.35 * habit, 0.0, 0.20 * habit);
            }
            Kind::Captain => {
                p.planted = Some(1.24);
                p.hands[0] = Vec3::new(0.205, 1.03 + 0.003 * breath, 0.075).lerp(p.hands[0], walk);
                p.elbows[0] = Vec3::new(1.0, 0.0, -0.8);
                reach(p, 0, Vec3::new(0.27, 1.17 + 0.03 * beat, 0.33), talk);
                p.look(0.0, 0.10 * habit, -0.16 * habit);
            }
            Kind::Heavy => {
                p.planted = Some(1.075);
                reach(p, 0, Vec3::new(0.30, 1.22 + 0.03 * beat, 0.42), talk);
                // Strokes the beard.
                let stroke = Vec3::new(0.10, 1.44 + 0.035 * (self.clock * 2.6).sin() as f32, 0.31);
                reach(p, 0, stroke, habit);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, -0.7, 0.0), habit);
                p.look(0.0, 0.12 * habit, 0.10 * habit);
            }
            Kind::Citizen | Kind::Mother | Kind::Regular | Kind::Waitress | Kind::Waiter => {
                if self.holding[1] == Some(Item::Phone) {
                    p.hands[1] = Vec3::new(-0.055, 1.255 + 0.003 * breath, 0.290);
                    p.elbows[1] = Vec3::new(-1.0, -0.6, -0.4);
                    p.look(-0.05, 0.34, 0.0);
                } else if self.holding[1] == Some(Item::Tray) {
                    self.carry_tray(p);
                }
                if self.holding[0].is_none() {
                    reach(p, 0, Vec3::new(0.25, 1.15 + 0.03 * beat, 0.32), talk);
                    // Straightens the collar.
                    let collar = p.at_face(Vec3::new(0.060, 1.400, 0.145));
                    reach(p, 0, collar, habit);
                }
            }
            Kind::Builder => {
                // Fists on the belt.
                p.hands[0] = Vec3::new(0.245, 1.000, 0.040).lerp(p.hands[0], walk);
                p.hands[1] = Vec3::new(-0.245, 1.000, 0.040).lerp(p.hands[1], walk);
                p.elbows = [Vec3::new(1.0, 0.0, -0.3), Vec3::new(-1.0, 0.0, -0.3)];
                p.bend_torso(-0.05, 0.0, 0.0);
                reach(p, 0, Vec3::new(0.34, 1.26 + 0.04 * beat, 0.38), talk);
                // Pushes the hard hat back.
                reach(p, 1, Vec3::new(-0.165, 1.690, 0.120), habit);
                p.elbows[1] = p.elbows[1].lerp(Vec3::new(-1.0, -0.1, -0.1), habit);
            }
            Kind::Child => {
                // Cannot stand still for a moment.
                let hop = self.now_and_then(3.7, 0.55, 91) * still;
                let bounce = (self.clock * 10.0).sin().max(0.0) as f32 * hop;
                p.leap.y += 0.10 * bounce;
                for i in 0..2 {
                    let sd = [1.0, -1.0][i];
                    p.feet[i].pitch += 0.6 * bounce;
                    p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.36, 1.18 + 0.12 * bounce, 0.10), 0.35 + 0.5 * hop);
                }
                p.bend_torso(0.0, 0.25 * hop * self.twitch(1.6, 92), 0.0);
                // Waves with the whole arm.
                let wave = talk.max(habit);
                reach(p, 1, Vec3::new(-0.40 + 0.05 * beat, 1.66, 0.12), wave);
                p.elbows[1] = p.elbows[1].lerp(Vec3::new(-0.8, -0.8, -0.1), wave);
            }
            Kind::Jogger => {
                // Never stops, not even at a red light.
                let ph = (self.clock * 8.4) as f32;
                for i in 0..2 {
                    let sd = [1.0, -1.0][i];
                    let up = (ph + i as f32 * PI).sin();
                    p.feet[i].lift += 0.115 * up.max(0.0) * still;
                    p.feet[i].pitch += 0.55 * up.max(0.0) * still;
                    p.hands[i] = Vec3::new(sd * 0.215, 1.17 + 0.09 * up, 0.22 + 0.10 * up);
                    p.elbows[i] = Vec3::new(sd * 0.7, -0.2, -1.0);
                }
                p.shift.y += (0.022 * (ph * 2.0).sin() - 0.02) * still;
                p.bend_torso(-0.02, 0.10 * ph.sin() * still, 0.0);
            }
            _ => {
                // The medic never stops wringing their hands.
                let rub = 0.020 * (self.clock * 2.3).sin() as f32;
                p.hands[0] = Vec3::new(0.060, 1.065 + rub, 0.215).lerp(p.hands[0], walk);
                p.hands[1] = Vec3::new(-0.055, 1.045 - rub, 0.235).lerp(p.hands[1], walk);
                p.elbows = [Vec3::new(1.0, -0.5, -0.6), Vec3::new(-1.0, -0.5, -0.6)];
                p.bend_torso(0.10, 0.0, 0.0);
                p.look(0.03 * self.twitch(0.8, 9), -0.08, 0.08 * self.twitch(0.5, 10));
                reach(p, 1, Vec3::new(-0.28, 1.20 + 0.03 * beat, 0.30), talk);
                // Pushes the goggles straight.
                reach(p, 1, Vec3::new(-0.115, 1.545, 0.185), habit);
            }
        }
    }

    fn pose_stalker(&self, p: &mut Pose, walk: f32) {
        let still = 1.0 - self.stare;
        let breath = (self.clock * mix(0.9, 3.4, self.hunting) as f64).sin() as f32 * still;
        let calm = (1.0 - self.hunting) * (1.0 - self.stagger) * still;
        let (hunt, wary, search) = (self.hunting * still, self.wary * still, self.searching * still);
        p.shift.y -= 0.10 * hunt + 0.12 * search - 0.05 * wary;
        // Hunched and swaying; low and long when it hunts; bolt upright when it hears something.
        let lean = 0.10 + 0.26 * search + 0.46 * hunt * walk + 0.12 * hunt - 0.16 * wary;
        p.bend_torso(
            lean + 0.020 * breath + 0.02 * p.swing.abs() + self.flinch.x * 0.6,
            0.06 * self.drift(0.4, 1.0) * calm + 0.12 * p.swing * hunt,
            0.05 * p.swing * walk,
        );
        // The head stays level like a hunting bird's, then snaps to a new angle.
        let sniff = search * (0.5 + 0.5 * (self.clock * 9.0).sin() as f32) * self.now_and_then(2.4, 0.55, 3);
        p.look(
            self.look[0] + calm * (0.55 * self.twitch(0.35, 4) + 0.10 * self.drift(0.6, 5.0)) * (1.0 - wary) * (1.0 - 0.5 * search)
                + 0.5 * search * self.twitch(0.8, 6),
            self.look[1] * 0.6 - lean * 0.85 + 0.30 * search + 0.10 * sniff,
            wary * (0.42 + 0.12 * self.twitch(1.2, 7)) + 0.12 * calm * self.twitch(0.3, 8),
        );
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let sw = p.swing * sd;
            let rest = p.hands[i];
            let hang = rest + Vec3::new(0.0, 0.0, 0.10 - 0.24 * sw) + Vec3::Y * 0.02 * self.drift(0.5, i as f32);
            // Claws lead when it runs, reaching in turn for the next metre of ground.
            let grasp = Vec3::new(sd * 0.40, 1.50 - 0.18 * sw, 0.72 - 0.42 * sw);
            let sweep = Vec3::new(sd * (0.42 + 0.18 * self.drift(0.9, 3.0 + i as f32)), 1.02, 0.55);
            p.hands[i] = hang.lerp(sweep, search * 0.8).lerp(grasp, hunt);
            p.elbows[i] = Vec3::new(sd * 0.9, 0.15, -1.0);
            p.hand_turn[i] = Quat::from_rotation_x(-0.25 * hunt - 0.05 * self.twitch(0.9, 20 + i as u32));
        }
        let mut open = 0.05 * wary + 0.16 * sniff + 0.22 * hunt + 0.04 * hunt * breath;

        // It has seen you: not a breath, only the face turned to you on its side, and the jaws part.
        let stare = self.stare * (1.0 - self.stagger);
        p.bend_torso(0.16 * stare, 0.0, 0.0);
        p.look(self.look[0] * 0.4 * stare, (self.look[1] * 0.4 - 0.02) * stare, 0.62 * stare);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.60, 1.12, 0.16), stare);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, 0.25, -0.5), stare);
            p.hand_turn[i] = p.hand_turn[i].slerp(Quat::from_rotation_x(-0.55), stare);
        }
        open = open.max(0.42 * stare);

        // Rears up with both arms spread, then folds down over the victim.
        let (cocked, blow) = (self.raised, self.blow);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let up = Vec3::new(sd * 0.82, 2.86 + 0.02 * self.twitch(9.0, 30 + i as u32), 0.16);
            p.hands[i] = p.hands[i].lerp(up, cocked);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, -0.2, -0.6), cocked);
            let low = [1.62, 1.84][i];
            p.hands[i] = p.hands[i].lerp(Vec3::new(-sd * 0.10, low, 1.12), blow);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, 0.3, -0.2), blow);
            p.hand_turn[i] = p.hand_turn[i]
                .slerp(Quat::from_rotation_x(-0.75), cocked)
                .slerp(Quat::from_rotation_x(0.55), blow);
        }
        p.bend_torso(-0.42 * cocked + 0.42 * blow, 0.0, 0.0);
        p.look(0.0, 0.25 * cocked - 0.28 * blow, 0.0);
        p.shift.y -= 0.10 * cocked + 0.16 * blow;
        p.shift.z += -0.06 * cocked + 0.12 * blow;
        open = open.max(0.75 * cocked).max(0.55 * blow);

        // Hurt: doubles over the core and shudders.
        let g = self.stagger * (1.0 - self.bound);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let clutch = Vec3::new(sd * 0.16, 1.98 + 0.06 * i as f32, 0.34);
            p.hands[i] = p.hands[i].lerp(clutch, g);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, -0.5, 0.0), g);
        }
        p.bend_torso(0.34 * g, 0.05 * g * self.twitch(7.0, 40), 0.10 * g * self.twitch(3.0, 41));
        p.look(0.35 * g * self.twitch(3.5, 42), -0.15 * g, 0.3 * g * self.twitch(2.5, 43));
        p.shift.y -= 0.30 * g;
        open = open.max(0.45 * g);

        // Bound: arms dragged out and back, the body heaving forward against the thread.
        let n = self.bound;
        let heave = n * (0.5 + 0.5 * (self.clock * 3.1).sin() as f32).powi(2);
        let shake = n * self.twitch(17.0, 50);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let taut = Vec3::new(sd * (1.02 - 0.16 * heave), 2.02 - 0.10 * i as f32, -0.42 + 0.22 * heave);
            p.hands[i] = p.hands[i].lerp(taut + Vec3::Y * 0.03 * shake, n);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd * 0.3, 0.8, -0.6), n);
            p.hand_turn[i] = p.hand_turn[i].slerp(Quat::from_rotation_x(-0.9), n);
        }
        p.bend_torso(0.20 * n + 0.26 * heave + 0.02 * shake, 0.10 * n * self.drift(1.1, 8.0), 0.03 * shake);
        p.look(self.look[0] * 0.3 * n + 0.12 * shake, -0.30 * n - 0.20 * heave, 0.25 * n * self.drift(0.9, 9.0));
        p.shift.y -= 0.16 * n + 0.08 * heave;
        p.shift.z += 0.06 * n + 0.12 * heave;
        open = open.max(0.35 * n + 0.45 * heave);

        p.jaws = open;
        let beat = (self.clock * mix(4.2, 10.0, hunt) as f64).sin() as f32;
        p.core = 1.0 + (0.05 + 0.05 * hunt) * beat + 0.12 * cocked;
    }

    fn pose_drone(&self, p: &mut Pose, walk: f32) {
        let still = 1.0 - self.stare;
        let hunt = self.hunting.max(0.5 * self.wary) * still;
        let nerves = mix(1.0, 1.9, hunt);
        let breath = (self.clock * mix(3.0, 8.0, self.hunting) as f64).sin() as f32 * still;
        p.shift.y -= 0.025 * walk - 0.012 * breath * 0.4;
        p.shift.y += 0.030 * walk * (TAU * 2.0 * self.phase).sin();
        let lean = 0.10 + 0.22 * walk + 0.10 * self.searching - 0.10 * self.wary;
        p.bend_torso(
            lean + 0.025 * breath + self.flinch.x * 0.5,
            0.10 * still * self.twitch(1.1 * nerves as f64, 1),
            0.10 * still * self.twitch(0.8 * nerves as f64, 2) + 0.10 * p.swing,
        );
        // The ear swivels in snaps; listening makes it freeze and tilt.
        let idle = (1.0 - 0.75 * self.wary) * still;
        p.look(
            self.look[0] * 0.9 + 0.60 * idle * (1.0 - 0.7 * hunt) * self.twitch(0.9, 3),
            -0.28 - 0.10 * walk + 0.16 * idle * self.twitch(1.3, 4) - 0.18 * self.wary,
            0.40 * self.wary + 0.28 * idle * self.twitch(0.7, 5),
        );
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let sw = p.swing * sd;
            // Knuckles scuttle along opposite the feet.
            let lift = (-(TAU * self.phase).sin() * sd).max(0.0) * walk;
            p.hands[i] += Vec3::new(
                0.03 * self.twitch(1.4, 10 + i as u32) * (1.0 - walk),
                0.02 + 0.03 * walk + 0.08 * lift + 0.03 * self.twitch(1.0, 12 + i as u32).max(0.0),
                0.05 + 0.05 * walk - 0.15 * sw,
            );
            p.elbows[i] = Vec3::new(sd * 1.0, 0.3, -0.8);
        }
        p.jaws = 0.10 + 0.35 * hunt * (0.5 + 0.5 * breath) + 0.15 * self.twitch(1.7, 6).max(0.0);

        // Nose to the ground, casting from side to side, with short snorts.
        let sniff = self.searching * still * (1.0 - self.stagger);
        if sniff > 0.01 {
            let cast = (self.clock * 2.1 + self.seed as f64).sin() as f32;
            let snort = (self.clock * 15.0).sin().max(0.0) as f32 * self.now_and_then(1.7, 0.5, 84);
            p.shift.y -= 0.055 * sniff;
            p.bend_torso(0.22 * sniff, 0.30 * cast * sniff, 0.0);
            p.look(0.45 * cast * sniff, (0.30 + 0.12 * snort) * sniff, 0.0);
            p.jaws = mix(p.jaws, 0.08 + 0.18 * snort, sniff);
        }

        // In a chase the scuttle becomes a bound: both arms, then both legs.
        let speed = self.velocity.length();
        let bound = walk * smooth(2.4, 3.6, speed) * still;
        if bound > 0.01 {
            let own = hash(47, self.seed);
            let a = TAU * (self.phase * 2.0 + 0.15 * own);
            p.leap.y += 0.075 * (0.5 + 0.5 * a.sin()) * bound;
            p.bend_torso((0.10 + 0.22 * a.cos()) * bound, 0.10 * (own - 0.5) * bound, 0.0);
            p.look(0.0, -0.20 * a.cos() * bound, 0.0);
            for i in 0..2 {
                let sd = [1.0, -1.0][i];
                let paw = Vec3::new(sd * 0.21, 0.13 + 0.15 * (a + 0.4 * i as f32).sin().max(0.0), 0.16 + 0.24 * (a + 0.4 * i as f32).cos());
                p.hands[i] = p.hands[i].lerp(paw, 0.85 * bound);
            }
        }

        // It has noticed you: every twitch stops, the horn points at you and slowly opens.
        let stare = self.stare * (1.0 - self.stagger);
        p.shift.y -= 0.03 * stare;
        p.look(self.look[0] * 0.1 * stare, 0.16 * stare, 0.42 * stare * (1.0 - self.wary));
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.30, 0.10, 0.22), stare);
        }
        p.jaws = p.jaws.max(0.5 * stare);

        // Pounce: coils, then the whole body leaves the ground.
        let (coil, leap) = (self.raised, self.blow);
        p.shift.y -= 0.085 * coil;
        p.bend_torso(0.12 * coil, 0.0, 0.0);
        p.leap = Vec3::new(0.0, 0.24 * self.hop, 0.34 * leap);
        p.bend_torso(-0.35 * leap, 0.0, 0.0);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.20, 0.20, -0.08), coil * 0.8);
            p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.12, 0.60, 0.42), leap);
            p.hand_turn[i] = Quat::from_rotation_x(-0.9 * leap);
            p.feet[i].lift += 0.10 * self.hop;
            p.feet[i].pitch += 0.6 * self.hop;
        }
        p.jaws = p.jaws.max(0.8 * leap).max(0.5 * coil);

        let g = self.stagger * (1.0 - self.bound);
        p.bend_torso(0.25 * g, 0.25 * g * self.twitch(6.0, 20), 0.3 * g * self.twitch(5.0, 21));
        p.look(0.7 * g * self.twitch(7.0, 22), 0.2 * g, 0.5 * g * self.twitch(6.0, 23));
        p.shift.y -= 0.08 * g;

        // Bound: thrashes against the thread, arms pulled out sideways.
        let n = self.bound;
        let heave = n * (0.5 + 0.5 * (self.clock * 5.3).sin() as f32).powi(2);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.46, 0.44, -0.12 + 0.12 * heave), n);
        }
        p.bend_torso(-0.10 * n + 0.30 * heave, 0.18 * n * self.twitch(5.0, 24), 0.0);
        p.look(0.35 * n * self.twitch(6.0, 25), -0.15 * heave, 0.0);
        p.shift.z += 0.06 * heave;
        p.jaws = p.jaws.max(0.7 * heave);

        p.core = 1.0 + 0.12 * breath * (0.4 + 0.6 * hunt);
    }

    /// Knees give way, then the body topples and stays on the floor.
    fn pose_fall(&self, p: &mut Pose, t: f32) {
        let size = p.piv(b::HEAD).y;
        // Tall bodies take longer to hit the ground.
        let time = 0.55 + 0.22 * size;
        let buckle = smooth(0.0, time * 0.45, t);
        let u = ((t - time * 0.30) / (time * 0.70)).clamp(0.0, 1.0);
        let settle = (t - time).max(0.0);
        let bounce = 0.05 * (-settle * 7.0).exp() * (settle * 16.0).sin().abs();
        let fall = u * u * (1.6 - 0.6 * u) - bounce;
        let flat = smooth(0.35, 1.0, u);
        let hip = p.piv(b::PELVIS).y;

        p.shift = p.shift * (1.0 - buckle) - Vec3::Y * hip * 0.42 * buckle * (1.0 - flat);
        p.leap *= 1.0 - buckle;
        p.planted = None;
        let twitching = (1.0 - smooth(0.0, 1.6, settle)) * u;
        let onto_back = self.kind == Kind::Drone;
        let tip = if onto_back { -1.45 } else { 1.55 } * fall;
        let skew = [0.35, -0.35][(self.seed % 2) as usize] * fall;
        p.fall = Quat::from_rotation_y(skew) * Quat::from_rotation_x(tip) * Quat::from_rotation_y(skew * 1.2);
        p.grounded = u;
        p.hips = p.hips.slerp(Quat::IDENTITY, buckle);
        p.torso = p.torso.slerp(turn_yxz(0.12, if onto_back { 0.10 } else { -0.10 }, 0.08), buckle);
        p.neck = p.neck.slerp(Quat::from_rotation_y(0.4), buckle);
        p.head = p.head.slerp(turn_yxz(0.5, if onto_back { 0.0 } else { -0.55 }, 0.25), buckle);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let sh = p.piv(b::UPPER_ARM[i]);
            let arm = sh.y - p.piv(b::HAND[i]).y;
            // One arm thrown past the head, one beside the body.
            let (end, limp) = if (i == 0) == self.seed.is_multiple_of(2) {
                (sh + Vec3::new(sd * arm * 0.45, arm * 0.62, -arm * 0.02), flat)
            } else {
                (sh + Vec3::new(sd * arm * 0.52, -arm * 0.62, -arm * 0.10 * flat), buckle)
            };
            let jerk = 0.05 * size * twitching * self.twitch(11.0, 50 + i as u32);
            p.hands[i] = p.hands[i].lerp(end + Vec3::Y * jerk, limp);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, 0.0, -0.3), limp);
            p.hand_turn[i] = p.hand_turn[i].slerp(Quat::IDENTITY, buckle);
            let rest = p.piv(b::FOOT[i]);
            let [h, k, a] = [b::THIGH[i], b::SHIN[i], b::FOOT[i]].map(|j| p.piv(j));
            let foot = &mut p.feet[i];
            let spread = Vec3::new(rest.x * 1.35, 0.0, rest.z + hip * [0.06, -0.10][i]);
            foot.at = foot.at.lerp(spread, buckle);
            foot.lift = foot.lift * (1.0 - buckle)
                + hip * [0.02, 0.10][i] * flat
                + jerk.abs() * if onto_back { 1.5 } else { 0.3 };
            foot.pitch = mix(foot.pitch, if onto_back { 0.3 } else { 1.1 }, flat);
            if !onto_back {
                // Face down, the legs trail almost straight and the knees roll outward.
                let long = h.distance(k) + k.distance(a);
                foot.lift = mix(foot.lift, h.y - long * [0.985, 0.94][i], flat);
                foot.yaw = mix(foot.yaw, sd * 0.9, flat);
            }
        }
        p.jaws = mix(p.jaws, 0.35, buckle);
        // The fire goes out.
        p.core *= 1.0 - smooth(0.15, time + 0.5, t);
    }

    /// Bone matrices to renderer submesh matrices.
    fn to_submeshes(&self, s: &Sense, bones: [Mat4; b::COUNT]) -> Vec<Mat4> {
        let mut prefix = Mat4::IDENTITY;
        if s.player.is_some() && s.tf.scale.min_element() > 0.05 {
            // The simulation squashes the hero's transform to crouch; the pose does it properly.
            prefix = Mat4::from_scale(s.tf.scale.recip());
        }
        if s.monster.is_some_and(|m| !m.alive) {
            let ash = smooth(CRUMBLE[0], CRUMBLE[1], self.since_death);
            prefix = Mat4::from_scale(Vec3::new(1.0 - 0.15 * ash, 1.0 - 0.98 * ash, 1.0 - 0.15 * ash));
        }
        if self.looks.height != 1.0 {
            prefix *= Mat4::from_scale(Vec3::splat(self.looks.height));
        }
        let turn = Mat4::from_rotation_y(if s.rig.turned { PI } else { 0.0 });
        let holding = self.in_hands();
        s.rig
            .submesh_bones
            .iter()
            .enumerate()
            .map(|(part, &bone)| {
                if self.looks.shows(part, holding) {
                    prefix * turn * bones[bone] * turn
                } else {
                    Mat4::from_scale(Vec3::ZERO)
                }
            })
            .collect()
    }
}

/// Ankle target in rig space.
#[derive(Clone, Copy, Debug)]
struct Foot {
    at: Vec3,
    /// Clearance added on top of the height that keeps the sole on the floor.
    lift: f32,
    pitch: f32,
    yaw: f32,
}

/// What the layers above agree on before joints are solved. Lengths are those of an adult;
/// [`Pose::solve`] shrinks them to `unit`.
#[derive(Clone)]
struct Pose {
    rig: &'static CharacterRig,
    kind: Kind,
    unit: f32,
    /// Pelvis offset.
    shift: Vec3,
    hips: Quat,
    torso: Quat,
    neck: Quat,
    head: Quat,
    feet: [Foot; 2],
    /// Floor under each foot and under the body, above the entity's own height.
    ground: [f32; 2],
    footing: f32,
    /// Wrist targets that move with the torso.
    hands: [Vec3; 2],
    elbows: [Vec3; 2],
    hand_turn: [Quat; 2],
    /// Height at which the right hand holds a pole standing on the ground.
    planted: Option<f32>,
    /// Forward swing of the left leg in [-1, 1], and how much of a run this is.
    swing: f32,
    run: f32,
    jaws: f32,
    core: f32,
    /// Whole-body jump and topple.
    leap: Vec3,
    fall: Quat,
    grounded: f32,
    /// How much of the weight a chair carries.
    seated: f32,
    /// Tilt of a cup at the lips.
    sip: f32,
    /// The stick stands by itself.
    parked: bool,
    /// Where the arms were before the last change, and how much of that is left.
    late: Option<([ArmPose; 2], f32)>,
}

/// Wrist and elbow direction of one arm as seen from the torso, in real lengths.
#[derive(Clone, Copy, Debug)]
struct ArmPose {
    wrist: Vec3,
    elbow: Vec3,
    turn: Quat,
}

impl ArmPose {
    fn read(rig: &CharacterRig, m: &[Mat4; b::COUNT], i: usize, turn: Quat) -> Self {
        let back = m[b::TORSO].inverse();
        let joint = |bone: usize| back.transform_point3(m[bone].transform_point3(rig.pivots[bone]));
        let (shoulder, elbow, wrist) = (joint(b::UPPER_ARM[i]), joint(b::FOREARM[i]), joint(b::HAND[i]));
        let line = (wrist - shoulder).normalize_or(Vec3::NEG_Y);
        let out = elbow - shoulder;
        Self { wrist, elbow: (out - line * out.dot(line)).normalize_or(Vec3::NEG_Z), turn }
    }
}

fn turn_yxz(left: f32, down: f32, tilt: f32) -> Quat {
    Quat::from_rotation_y(left) * Quat::from_rotation_x(down) * Quat::from_rotation_z(tilt)
}

impl Pose {
    fn rest(rig: &'static CharacterRig, kind: Kind) -> Self {
        let unit = unit_of(rig, kind);
        let foot = |i: usize| Foot {
            at: rig.pivots[b::FOOT[i]] / unit * Vec3::new(1.0, 0.0, 1.0),
            lift: 0.0,
            pitch: 0.0,
            yaw: [0.12, -0.12][i],
        };
        Self {
            rig,
            kind,
            unit,
            shift: Vec3::ZERO,
            hips: Quat::IDENTITY,
            torso: Quat::IDENTITY,
            neck: Quat::IDENTITY,
            head: Quat::IDENTITY,
            feet: [foot(0), foot(1)],
            ground: [0.0; 2],
            footing: 0.0,
            hands: [rig.pivots[b::HAND[0]] / unit, rig.pivots[b::HAND[1]] / unit],
            elbows: [Vec3::new(0.35, 0.0, -1.0), Vec3::new(-0.35, 0.0, -1.0)],
            hand_turn: [Quat::IDENTITY; 2],
            planted: None,
            swing: 0.0,
            run: 0.0,
            jaws: 0.0,
            core: 1.0,
            leap: Vec3::ZERO,
            fall: Quat::IDENTITY,
            grounded: 0.0,
            seated: 0.0,
            sip: 0.0,
            late: None,
            parked: false,
        }
    }

    /// Rest position of a joint in adult lengths.
    fn piv(&self, bone: usize) -> Vec3 {
        self.rig.pivots[bone] / self.unit
    }

    /// A place at the face of an adult of 1.80 m, moved to where this person's face is.
    fn at_face(&self, v: Vec3) -> Vec3 {
        v + Vec3::Y * (self.piv(b::HEAD).y - 1.53)
    }

    /// Moves a share `k` of the way to another pose.
    fn blend(&mut self, to: &Pose, k: f32) {
        self.shift = self.shift.lerp(to.shift, k);
        self.hips = self.hips.slerp(to.hips, k);
        self.torso = self.torso.slerp(to.torso, k);
        self.neck = self.neck.slerp(to.neck, k);
        self.head = self.head.slerp(to.head, k);
        for i in 0..2 {
            let (a, z) = (&mut self.feet[i], &to.feet[i]);
            a.at = a.at.lerp(z.at, k);
            a.lift = mix(a.lift, z.lift, k);
            a.pitch = mix(a.pitch, z.pitch, k);
            a.yaw = mix(a.yaw, z.yaw, k);
            self.hands[i] = self.hands[i].lerp(to.hands[i], k);
            self.elbows[i] = self.elbows[i].lerp(to.elbows[i], k);
            self.hand_turn[i] = self.hand_turn[i].slerp(to.hand_turn[i], k);
        }
        self.leap = self.leap.lerp(to.leap, k);
        self.run = mix(self.run, to.run, k);
        self.sip = mix(self.sip, to.sip, k);
        if k > 0.5 {
            self.planted = to.planted;
        }
    }

    /// Adds a forward bend, a turn to the left and a tilt to the torso.
    fn bend_torso(&mut self, forward: f32, left: f32, tilt: f32) {
        self.torso = Quat::from_rotation_y(left) * self.torso * Quat::from_rotation_x(forward) * Quat::from_rotation_z(tilt);
    }

    /// Turns the head to the left and down, shared with the neck.
    fn look(&mut self, left: f32, down: f32, tilt: f32) {
        self.neck *= Quat::from_rotation_y(left * 0.4) * Quat::from_rotation_x(down * 0.4);
        self.head *= Quat::from_rotation_y(left * 0.6) * Quat::from_rotation_x(down * 0.6) * Quat::from_rotation_z(tilt);
    }

    /// A stick is set down and lifted together with the left foot, so it never slides either.
    fn pole_step(&self) -> Vec3 {
        let foot = self.feet[0];
        let rest = self.rig.pivots[b::FOOT[0]];
        Vec3::new(0.0, foot.lift, foot.at.z - rest.z)
    }

    fn solve(&self, actor: &Actor) -> [Mat4; b::COUNT] {
        if self.unit != 1.0 {
            let k = self.unit;
            let mut p = self.clone();
            p.shift *= k;
            p.leap *= k;
            p.footing *= k;
            for i in 0..2 {
                p.feet[i].at *= k;
                p.feet[i].lift *= k;
                p.ground[i] *= k;
                p.hands[i] *= k;
            }
            return p.solve_at_size(actor);
        }
        self.solve_at_size(actor)
    }

    /// All lengths are those of the rig from here on.
    fn solve_at_size(&self, actor: &Actor) -> [Mat4; b::COUNT] {
        let piv = &self.rig.pivots;
        let at = |parent: Mat4, bone: usize, r: Quat| {
            parent * Mat4::from_translation(piv[bone]) * Mat4::from_quat(r) * Mat4::from_translation(-piv[bone])
        };
        let mut m = [Mat4::IDENTITY; b::COUNT];

        // Feet: the ankle height that puts the lowest point of the pitched sole on the floor.
        let mut ankles = [Vec3::ZERO; 2];
        let mut soles = [Quat::IDENTITY; 2];
        for i in 0..2 {
            let f = self.feet[i];
            let rot = Quat::from_rotation_y(f.yaw) * Quat::from_rotation_x(f.pitch);
            let ankle = piv[b::FOOT[i]];
            let sole = &self.rig.hull[b::FOOT[i]];
            let under = sole.iter().map(|p| (rot * (*p - ankle)).y).fold(0.0, f32::min);
            let step = (self.ground[i] - self.footing) * (1.0 - self.grounded);
            ankles[i] = Vec3::new(f.at.x, f.lift + step - under * (1.0 - self.grounded), f.at.z);
            // Roll over the toes or the heel: the ankle travels so that the contact stays put.
            let end = if f.pitch > 0.0 {
                sole.iter().map(|p| p.z - ankle.z).fold(0.0, f32::max)
            } else {
                sole.iter().map(|p| p.z - ankle.z).fold(0.0, f32::min)
            };
            let rolled = end * f.pitch.cos() - ankle.y * f.pitch.sin();
            ankles[i] += Quat::from_rotation_y(f.yaw) * Vec3::Z * (end - rolled) * (1.0 - self.grounded);
            soles[i] = rot;
        }

        // Pelvis: as high as wanted, but low enough for both legs to reach their feet.
        let hip_at = |i: usize, shift: Vec3| piv[b::PELVIS] + shift + self.hips * (piv[b::THIGH[i]] - piv[b::PELVIS]);
        let mut shift = self.shift;
        for i in 0..2 {
            let thigh = piv[b::THIGH[i]].distance(piv[b::SHIN[i]]);
            let shin = piv[b::SHIN[i]].distance(piv[b::FOOT[i]]);
            let reach = (thigh + shin) * 0.992;
            let hip = hip_at(i, shift);
            let flat = Vec3::new(hip.x - ankles[i].x, 0.0, hip.z - ankles[i].z).length();
            let top = ankles[i].y + (reach * reach - flat * flat).max(0.04 * reach * reach).sqrt();
            // Soft minimum, so the hips glide instead of snapping when a leg runs out of length.
            let over = hip.y - top;
            let r = 0.05 * reach;
            shift.y -= if over > r {
                over
            } else if over > -r {
                (over + r) * (over + r) / (4.0 * r)
            } else {
                0.0
            };
        }
        m[b::PELVIS] = Mat4::from_translation(shift) * at(Mat4::IDENTITY, b::PELVIS, self.hips);
        for i in 0..2 {
            let hip = m[b::PELVIS].transform_point3(piv[b::THIGH[i]]);
            let knee_out = Quat::from_rotation_y(self.feet[i].yaw) * Vec3::Z;
            let (upper, lower, _) = solve_limb(
                [piv[b::THIGH[i]], piv[b::SHIN[i]], piv[b::FOOT[i]]],
                hip,
                ankles[i],
                Vec3::Z,
                knee_out,
            );
            let ankle = lower.transform_point3(piv[b::FOOT[i]]);
            m[b::THIGH[i]] = upper;
            m[b::SHIN[i]] = lower;
            m[b::FOOT[i]] = Mat4::from_translation(ankle)
                * Mat4::from_quat(soles[i])
                * Mat4::from_translation(-piv[b::FOOT[i]]);
        }

        // Spine. The torso starts from an upright frame: hips do not tilt the shoulders.
        m[b::TORSO] = at(Mat4::from_translation(shift), b::TORSO, self.torso);
        m[b::NECK] = at(m[b::TORSO], b::NECK, self.neck);
        m[b::HEAD] = at(m[b::NECK], b::HEAD, self.head);
        m[b::CORE] = m[b::TORSO]
            * Mat4::from_translation(piv[b::CORE])
            * Mat4::from_scale(Vec3::splat(self.core.max(0.0)))
            * Mat4::from_translation(-piv[b::CORE]);
        let (drag, sway) = (actor.drag.x, actor.sway.x);
        m[b::CAPE] = if self.kind == Kind::Hero {
            // A packed bag barely swings, but it does bounce on the back of a running man.
            let bounce = 0.055 * self.run * (2.0 * TAU * actor.phase - 0.9).cos();
            let r = Quat::from_rotation_x((0.22 * drag).clamp(-0.02, 0.10) + bounce.max(-0.02)) * Quat::from_rotation_z(0.15 * sway);
            at(m[b::TORSO], b::CAPE, r)
        } else {
            at(m[b::TORSO], b::CAPE, Quat::from_rotation_x(drag.max(-0.05)) * Quat::from_rotation_z(sway))
        };
        if self.kind == Kind::Stalker {
            m[b::JAW[0]] = at(m[b::HEAD], b::JAW[0], Quat::from_rotation_y(self.jaws));
            m[b::JAW[1]] = at(m[b::HEAD], b::JAW[1], Quat::from_rotation_y(-self.jaws));
        } else {
            m[b::JAW[0]] = at(m[b::HEAD], b::JAW[0], Quat::from_rotation_x(self.jaws));
            // Human heads wear their hair on this bone; it follows the skull a moment late.
            let nod = 0.035 * self.run * (2.0 * TAU * actor.phase - 1.2).sin();
            let lag = Quat::from_rotation_x((0.10 * drag).clamp(-0.03, 0.05) + nod) * Quat::from_rotation_z((0.22 * sway).clamp(-0.05, 0.05));
            m[b::JAW[1]] = at(m[b::HEAD], b::JAW[1], lag);
            let (gaze, lid, brow, mouth) = actor.face();
            let u = self.unit;
            let slide = |v: Vec3| m[b::HEAD] * Mat4::from_translation(v * u);
            let squeeze = |bone: usize, k: Vec3| {
                m[b::HEAD]
                    * Mat4::from_translation(piv[bone])
                    * Mat4::from_scale(k)
                    * Mat4::from_translation(-piv[bone])
            };
            let eyes = slide(Vec3::new(0.0052 * gaze[0], -0.0034 * gaze[1], -0.0010 * gaze[0].abs()));
            let brows = slide(Vec3::Y * 0.0075 * brow);
            let lids = squeeze(b::LIDS, Vec3::new(1.0, lid, 1.0));
            let lips = squeeze(b::MOUTH, Vec3::new(1.0 - 0.35 * mouth, 1.0 + 3.6 * mouth, 1.0));
            m[b::EYES] = eyes;
            m[b::BROWS] = brows;
            m[b::LIDS] = lids;
            m[b::MOUTH] = lips;
        }

        // Once the body lies down, the arms lie on the same floor as the trunk.
        let up = self.fall.inverse() * Vec3::Y;
        let height = |m: Mat4, points: &[Vec3]| {
            points.iter().map(|p| m.transform_point3(*p).dot(up)).fold(f32::MAX, f32::min)
        };
        let trunk = [b::PELVIS, b::TORSO, b::HEAD]
            .map(|bone| height(m[bone], &self.rig.hull[bone]))
            .into_iter()
            .fold(f32::MAX, f32::min);

        // Arms.
        for i in 0..2 {
            let shoulder = m[b::TORSO].transform_point3(piv[b::UPPER_ARM[i]]);
            let joints = [piv[b::UPPER_ARM[i]], piv[b::FOREARM[i]], piv[b::HAND[i]]];
            let mut target = m[b::TORSO].transform_point3(self.hands[i]);
            let mut pole = m[b::TORSO].transform_vector3(self.elbows[i]);
            let pole_held = self.planted.filter(|_| i == 1);
            let grip = pole_held.map(|h| Vec3::new(piv[b::PROP[1]].x, h, piv[b::PROP[1]].z) + self.pole_step());
            if let Some(g) = grip {
                target = g;
                pole = Vec3::new(-0.8, -0.6, -0.5);
            }
            let (mut upper, mut lower, mut dir) = solve_limb(joints, shoulder, target, Vec3::NEG_Z, pole);
            if let Some(g) = grip {
                // The palm, not the wrist, belongs on the pole.
                for _ in 0..3 {
                    let palm = g - dir * 0.085 + Vec3::X * 0.02;
                    (upper, lower, dir) = solve_limb(joints, shoulder, palm, Vec3::NEG_Z, pole);
                }
            }
            if let Some((from, w)) = &self.late {
                let wrist = if grip.is_some() { at(lower, b::HAND[i], Quat::IDENTITY).transform_point3(piv[b::HAND[i]]) } else { target };
                target = wrist.lerp(m[b::TORSO].transform_point3(from[i].wrist), *w);
                // The elbow turns about the arm, the short way round.
                let line = (target - shoulder).normalize_or(Vec3::NEG_Y);
                let flat = |v: Vec3| (v - line * v.dot(line)).normalize_or(line.any_orthonormal_vector());
                let (new, old) = (flat(pole), flat(m[b::TORSO].transform_vector3(from[i].elbow)));
                let angle = line.dot(new.cross(old)).atan2(new.dot(old));
                pole = Quat::from_axis_angle(line, angle * w) * new;
                (upper, lower, _) = solve_limb(joints, shoulder, target, Vec3::NEG_Z, pole);
            }
            if grip.is_none() && self.grounded == 0.0 {
                // Lift the wrist until no finger or blade dips into the ground.
                for _ in 0..5 {
                    let hand = at(lower, b::HAND[i], self.hand_turn[i]);
                    let held: &[Vec3] = if self.kind == Kind::Hero { &self.rig.hull[b::PROP[0]] } else { &[] };
                    let points = self.rig.hull[b::HAND[i]].iter().chain(held.iter().filter(|_| i == 0));
                    let low = points.map(|q| hand.transform_point3(*q).y).fold(0.01, f32::min);
                    if low >= 0.01 {
                        break;
                    }
                    target.y += 0.012 - low;
                    (upper, lower, _) = solve_limb(joints, shoulder, target, Vec3::NEG_Z, pole);
                }
            }
            let lying = smooth(0.6, 1.0, self.grounded);
            if lying > 0.0 {
                for _ in 0..4 {
                    let low = height(at(lower, b::HAND[i], self.hand_turn[i]), &self.rig.hull[b::HAND[i]]);
                    target += up * (trunk - low) * lying;
                    let level = pole - up * pole.dot(up) + up * 0.25;
                    (upper, lower, _) = solve_limb(joints, shoulder, target, Vec3::NEG_Z, pole.lerp(level, lying));
                }
            }
            m[b::UPPER_ARM[i]] = upper;
            m[b::FOREARM[i]] = lower;
            m[b::HAND[i]] = at(lower, b::HAND[i], self.hand_turn[i]);
            m[b::PROP[i]] = m[b::HAND[i]];
            if i == 1 && self.parked && self.kind.leans_on_pole() {
                m[b::PROP[i]] = Mat4::IDENTITY;
            } else if pole_held.is_some() {
                m[b::PROP[i]] = Mat4::from_translation(self.pole_step());
            } else if self.kind == Kind::Watchman {
                // The carbine hangs on the body; the hands only rest on it.
                m[b::PROP[i]] = m[b::TORSO];
            }
        }
        if self.kind == Kind::Hero {
            // The lantern hangs from the fist and swings on its own.
            let g = m[b::HAND[1]].transform_point3(piv[b::PROP[1]]);
            let gait = TAU * actor.phase;
            let push = self.swing.abs().max(self.run);
            let hang = Quat::from_rotation_x(actor.lantern[0].x + 0.05 * push * (2.0 * gait).sin())
                * Quat::from_rotation_z(actor.lantern[1].x + 0.10 * push * gait.sin() + 0.02 * actor.drift(1.3, 9.0));
            m[b::PROP[1]] = Mat4::from_translation(g) * Mat4::from_quat(hang) * Mat4::from_translation(-piv[b::PROP[1]]);
        }

        if self.kind == Kind::Hero {
            // When the hands are needed, the lantern hangs from the belt and the blade beside it.
            let hang = [
                (Vec3::new(0.205, 0.930, -0.060), Quat::from_rotation_x(1.75)),
                (Vec3::new(-0.225, 0.945, -0.085), Quat::from_rotation_x(actor.lantern[0].x * 0.6)),
            ];
            for (i, (to, r)) in hang.into_iter().enumerate() {
                let k = smooth(0.0, 1.0, actor.mv.stow[i]);
                if k < 0.001 {
                    continue;
                }
                let prop = b::PROP[i];
                let hand = m[prop].transform_point3(piv[prop]);
                let belt = m[b::PELVIS].transform_point3(to);
                let turn = Quat::from_mat4(&m[prop]).slerp(Quat::from_mat4(&m[b::PELVIS]) * r, k);
                m[prop] = Mat4::from_translation(hand.lerp(belt, k)) * Mat4::from_quat(turn) * Mat4::from_translation(-piv[prop]);
            }
        }
        if self.kind == Kind::Hero && self.seated > 0.0 {
            // The pack stands on the floor by the chair.
            let low = self.rig.hull[b::CAPE].iter().fold(f32::MAX, |a, p| a.min(p.y));
            let e = smooth(0.25, 0.85, self.seated);
            let to = Vec3::new(0.40, 0.0, 0.16) - Vec3::Y * low;
            let (r, t) = (Quat::from_mat4(&m[b::CAPE]), m[b::CAPE].w_axis.truncate());
            m[b::CAPE] = Mat4::from_rotation_translation(r.slerp(Quat::from_rotation_y(0.5), e), t.lerp(to, e));
        }
        if self.kind == Kind::Watchman && actor.holding[1] == Some(Item::Gun) {
            m[b::PROP[1]] = Mat4::from_scale(Vec3::ZERO);
        }
        actor.place_items(self, &mut m);

        // Coat panels: pushed by the legs, dragged by the air, never through the floor.
        let to_hips = m[b::PELVIS].inverse();
        for i in 0..2 {
            let hip = piv[b::THIGH[i]];
            let knee = to_hips.transform_point3(m[b::THIGH[i]].transform_point3(piv[b::SHIN[i]])) - hip;
            let heel = to_hips.transform_point3(m[b::SHIN[i]].transform_point3(piv[b::FOOT[i]])) - hip;
            // The boot sticks out behind the ankle and must not come through the cloth either.
            let boot = self.rig.hull[b::FOOT[i]].iter().fold(piv[b::FOOT[i]], |a, p| if p.z < a.z { *p } else { a });
            let boot = to_hips.transform_point3(m[b::FOOT[i]].transform_point3(boot)) - hip;
            let angle = |d: Vec3| (-d.z).atan2((-d.y).max(0.02));
            // Tails are thrown up at every landing and snap down late, one after the other.
            let landing = 2.0 * TAU * actor.phase - 1.4 - 0.7 * i as f32;
            let flutter = self.run * (0.13 * landing.sin() + 0.05 * (2.0 * landing + 0.6).sin() + 0.03 * (actor.clock * 13.0 + i as f64 * 1.9).sin() as f32);
            for (bone, back) in [(b::PANEL_FRONT[i], false), (b::PANEL_BACK[i], true)] {
                let points = &self.rig.hull[bone];
                if points.is_empty() {
                    m[bone] = m[b::PELVIS];
                    continue;
                }
                let hem = points.iter().fold(f32::MAX, |a, p| a.min(p.y));
                let waist = m[b::PELVIS].transform_point3(piv[bone]).y;
                // Low down the cloth bunches up, and what is left slides outward along the floor.
                let room = ((waist - 0.03) / (piv[bone].y - hem)).clamp(0.05, 1.0);
                let bunch = mix(room.max(0.70), 1.0, self.grounded);
                let drop = (room / bunch).clamp(0.0, 1.0).acos() * (1.0 - self.grounded);
                let x = if back {
                    (actor.drag.x + flutter)
                        .max(angle(knee) * 0.90 - 0.08)
                        .max(angle(heel) * 0.80 - 0.16)
                        .max((angle(boot) - 0.10) * 0.85 * self.run)
                        .clamp(-0.3, 0.85 + 0.10 * self.run)
                        .max(drop)
                } else {
                    (actor.drag.x * 0.25 - 0.02)
                        .min(angle(knee) * 0.84 + 0.16)
                        .min(angle(heel) * 0.85 + 0.20)
                        .clamp(-0.95, 0.3)
                        .min(-drop)
                };
                // Thrown up by a running knee, the cloth past it hangs down instead of sticking out.
                // On a chair the front lies on the thighs and the back is sat upon.
                let sit = self.seated;
                let x = mix(x, if back { -1.30 } else { angle(knee) - 0.10 }, sit);
                let long = piv[bone].y - hem;
                let bunch = mix(bunch, ((if back { 0.34 } else { 0.47 }) * self.unit / long).min(1.0), sit);
                let bunch = if back {
                    bunch * (1.0 - 0.16 * self.run * smooth(0.55, 0.95, x))
                } else { bunch * (1.0 - 0.30 * self.run * smooth(0.25, 0.8, -x)) };
                let spill = [0.5, -0.5][i] * (1.0 - bunch) * (1.0 - self.run) * (1.0 - sit);
                let r = Quat::from_rotation_x(x) * Quat::from_rotation_z(actor.sway.x * 0.6 + spill);
                m[bone] = m[b::PELVIS]
                    * Mat4::from_translation(piv[bone])
                    * Mat4::from_quat(r)
                    * Mat4::from_scale(Vec3::new(1.0, bunch, 1.0))
                    * Mat4::from_translation(-piv[bone]);
            }
        }

        // Jumping and falling move the finished figure as a whole.
        let mut root = Mat4::from_translation(self.leap) * Mat4::from_quat(self.fall);
        if self.grounded > 0.0 {
            let mut low = f32::MAX;
            for (bone, points) in self.rig.hull.iter().enumerate() {
                for p in points {
                    low = low.min((root * m[bone]).transform_point3(*p).y);
                }
            }
            let down = if low < 0.0 { -low } else { -low * self.grounded };
            root = Mat4::from_translation(Vec3::Y * down) * root;
        }
        root = Mat4::from_translation(Vec3::Y * self.footing) * root;
        m.map(|bone| root * bone)
    }
}

/// Two-bone IK. `joints` is the rest pose (root, middle, end), `rest_pole` and `pole` the side the
/// middle joint bends towards at rest and now. Returns both bone matrices and the lower direction.
fn solve_limb(joints: [Vec3; 3], root: Vec3, target: Vec3, rest_pole: Vec3, pole: Vec3) -> (Mat4, Mat4, Vec3) {
    let (l1, l2) = (joints[0].distance(joints[1]), joints[1].distance(joints[2]));
    let line = target - root;
    let dist = line.length().clamp((l1 - l2).abs() + 0.02 * l1, (l1 + l2) * 0.998);
    let dir = line.normalize_or(Vec3::NEG_Y);
    let side = (pole - dir * pole.dot(dir)).normalize_or(dir.any_orthonormal_vector());
    let along = (l1 * l1 + dist * dist - l2 * l2) / (2.0 * dist);
    let out = (l1 * l1 - along * along).max(0.0).sqrt();
    let middle = root + dir * along + side * out;
    let end = root + dir * dist;
    let hinge = dir.cross(side);
    let rest_dir = (joints[2] - joints[0]).normalize();
    let rest_side = (rest_pole - rest_dir * rest_pole.dot(rest_dir)).normalize();
    let rest_hinge = rest_dir.cross(rest_side);
    let turn = |from: Vec3, to: Vec3| {
        let frame = |d: Vec3, h: Vec3| {
            let h = (h - d * h.dot(d)).normalize_or(d.any_orthonormal_vector());
            Mat4::from_cols(h.extend(0.0), d.extend(0.0), h.cross(d).extend(0.0), Vec3::ZERO.extend(1.0))
        };
        frame(to, hinge) * frame(from, rest_hinge).transpose()
    };
    let d1 = (middle - root).normalize_or(dir);
    let d2 = (end - middle).normalize_or(dir);
    let upper = Mat4::from_translation(root)
        * turn((joints[1] - joints[0]).normalize(), d1)
        * Mat4::from_translation(-joints[0]);
    let lower = Mat4::from_translation(middle)
        * turn((joints[2] - joints[1]).normalize(), d2)
        * Mat4::from_translation(-joints[1]);
    (upper, lower, d2)
}

/// Slow breathing of an open Rift: the wound swells while loose shards drift around it.
fn rift_pose(clock: f64, active: bool) -> Vec<Mat4> {
    let center = Vec3::new(0.0, 1.92, 0.0);
    let wave = |rate: f64, salt: f64| (clock * rate + salt).sin() as f32;
    let about = |r: Quat, scale: Vec3, offset: Vec3| {
        Mat4::from_translation(center + offset)
            * Mat4::from_scale_rotation_translation(scale, r, Vec3::ZERO)
            * Mat4::from_translation(-center)
    };
    let k = if active { 1.0 } else { 0.0 };
    vec![
        Mat4::IDENTITY,
        Mat4::IDENTITY,
        Mat4::IDENTITY,
        about(
            Quat::from_rotation_y(0.05 * k * wave(0.6, 0.0)),
            Vec3::ONE,
            Vec3::Y * 0.05 * k * wave(0.9, 1.0),
        ),
        about(
            Quat::from_rotation_z(0.02 * k * wave(1.1, 2.0)),
            Vec3::new(1.0 + 0.10 * k * wave(1.9, 0.0), 1.0 + 0.03 * k * wave(1.3, 0.7), 1.0),
            Vec3::ZERO,
        ),
    ]
}

#[cfg(test)]
mod tests;
