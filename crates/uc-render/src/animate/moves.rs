//! Bodies in motion and at work: running, braking, banking into turns, and one-off actions such
//! as shouldering a door. Also what a body feels around itself: walls, lintels, monsters.

use super::*;
use uc_core::{VisualEvent, VisualEventKind};
use uc_ecs::PrimitiveMesh;

/// An action that is shown once, or for as long as it is asked for again.
///
/// Throwing a bell, spilling oil, lighting it and picking up a Remnant start by themselves;
/// the rest has to be asked for with [`ActorAnimator::play`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Hand on the handle, a careful push, a look through the gap.
    OpenDoor,
    /// Run-up and a blow with the shoulder. Impact at [`Gesture::beat`].
    ShoulderDoor,
    PickUp,
    /// Keeps pouring while it is asked for.
    PourOil,
    /// Strikes a match and drops it ahead.
    Ignite,
    ThrowBell,
    /// Looks over the shoulder.
    LookBack,
    /// Puts a key into a lock and turns it.
    TurnKey,
    /// Leans into something heavy with both hands. Keeps pushing while it is asked for.
    PushHeavy,
    /// Reaches down and pulls somebody to their feet.
    HelpUp,
    /// Hand on the heart and a nod. For people the hero has helped.
    Thank,
    /// A Drone at a shut door. Keeps going while it is asked for.
    Scratch,
    /// A Drone pressing itself through a gap. Keeps going while it is asked for.
    Squeeze,
    /// The Stalker rips a door off and throws it aside.
    TearDoor,
}

impl Gesture {
    /// Whole length in seconds. Repeating ones fade out this long after the last request.
    pub fn length(self) -> f32 {
        match self {
            Gesture::OpenDoor => 1.05,
            Gesture::ShoulderDoor => 0.95,
            Gesture::PickUp => 1.05,
            Gesture::PourOil => 1.60,
            Gesture::Ignite => 1.35,
            Gesture::ThrowBell => 0.75,
            Gesture::LookBack => 0.90,
            Gesture::TurnKey => 1.30,
            Gesture::PushHeavy => 0.60,
            Gesture::HelpUp => 1.70,
            Gesture::Thank => 1.90,
            Gesture::Scratch | Gesture::Squeeze => 0.40,
            Gesture::TearDoor => 1.90,
        }
    }

    /// Seconds from the start to the moment that matters: the door gives way, the hand closes,
    /// the match falls. The world should change at this moment.
    pub fn beat(self) -> f32 {
        match self {
            Gesture::OpenDoor => 0.35,
            Gesture::ShoulderDoor => 0.30,
            Gesture::PickUp => 0.42,
            Gesture::PourOil => 0.30,
            Gesture::Ignite => 0.78,
            Gesture::ThrowBell => 0.16,
            Gesture::TearDoor => 0.80,
            Gesture::TurnKey => 0.75,
            Gesture::HelpUp => 0.55,
            _ => 0.0,
        }
    }

    fn repeats(self) -> bool {
        matches!(self, Gesture::PourOil | Gesture::Scratch | Gesture::Squeeze | Gesture::PushHeavy)
    }
}

/// Something small carried in the left hand until it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carried {
    Fuse,
    Key,
}

/// Where the player is in their stride. See [`ActorAnimator::player_step`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepPhase {
    /// 0 when a foot touches down, rising to 1 when the other one does.
    pub phase: f32,
    /// Which foot came down last.
    pub left: bool,
    /// 0 standing, 1 walking or faster.
    pub walk: f32,
    /// 0 up to a jog, 1 in a full sprint.
    pub sprint: f32,
    /// How deep into exhaustion.
    pub tired: f32,
}

/// Nearest living monster in play.
#[derive(Clone, Copy, Debug)]
pub(super) struct Threat {
    pub at: Vec3,
    pub chasing: bool,
    /// A blow is on its way.
    pub swinging: bool,
}

impl Threat {
    pub fn nearest(world: &World, from: Vec3) -> Option<Self> {
        world
            .monsters
            .iter()
            .filter(|(_, m)| m.alive && !m.brain.dormant)
            .filter_map(|(id, m)| Some((m, world.transforms.get(id)?.position)))
            .filter(|(_, p)| p.y > OUT_OF_PLAY_Y)
            .map(|(m, p)| (p.distance(from), m, p))
            .filter(|(far, ..)| *far < 25.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, m, at)| Threat {
                at,
                chasing: m.alert == AlertState::Chasing,
                swinging: m.brain.attack_windup > 0.0,
            })
    }
}

/// Boxes around the player that a body can touch.
#[derive(Clone, Debug, Default)]
pub(super) struct Walls {
    boxes: Vec<(Vec3, Quat, Vec3)>,
    center: Vec3,
    taken: Option<f64>,
}

impl Walls {
    pub const REACH: f32 = 16.0;

    /// Looks around again when the player has moved on or a door may have opened.
    pub fn refresh(&mut self, world: &World, player: Vec3, time: f64) {
        if self.taken.is_some_and(|t| time - t < 0.4 && time >= t) && self.center.distance(player) < 2.0 {
            return;
        }
        (self.center, self.taken) = (player, Some(time));
        self.boxes.clear();
        for (id, mesh) in &world.meshes {
            let PrimitiveMesh::Box { half_extents } = *mesh else {
                continue;
            };
            let Some(tf) = world.transforms.get(id) else {
                continue;
            };
            let half = half_extents * tf.scale;
            let off = (tf.position - player).abs();
            // Floors, steps and small things are not walls.
            if off.x.max(off.z) > half.length() + Self::REACH
                || half.y < 0.10
                || tf.position.y + half.y < player.y + 0.6
                || world.players.contains_key(id)
                || world.monsters.contains_key(id)
                || world.npcs.contains_key(id)
            {
                continue;
            }
            self.boxes.push((tf.position, tf.rotation.inverse(), half));
        }
    }

    /// Distance from `from` along the unit vector `dir` to the nearest box, if within `reach`.
    pub fn probe(&self, from: Vec3, dir: Vec3, reach: f32) -> Option<f32> {
        let mut best = reach;
        let mut hit = false;
        for (at, turn, half) in &self.boxes {
            let (o, d) = (*turn * (from - *at), *turn * dir);
            let (mut near, mut far) = (0.0_f32, best);
            for i in 0..3 {
                if d[i].abs() < 1.0e-5 {
                    if o[i].abs() > half[i] {
                        far = -1.0;
                    }
                    continue;
                }
                let (a, z) = ((-half[i] - o[i]) / d[i], (half[i] - o[i]) / d[i]);
                near = near.max(a.min(z));
                far = far.min(a.max(z));
            }
            // Starting inside a box says nothing useful.
            if near < far && near > 0.0 {
                best = near;
                hit = true;
            }
        }
        hit.then_some(best)
    }
}

/// Thin slabs and stairs that people walk on. The entities stand on a plane or a ramp below them.
#[derive(Clone, Debug, Default)]
pub(super) struct Ground {
    /// Middle of the top side, turn, half size, and how far above or below it still counts.
    slabs: Vec<(Vec3, Quat, Vec3, f32)>,
    taken: Option<(usize, f64)>,
}

impl Ground {
    pub fn refresh(&mut self, world: &World, time: f64) {
        if self.taken.is_some_and(|(n, t)| n == world.meshes.len() && (0.0..5.0).contains(&(time - t))) {
            return;
        }
        self.taken = Some((world.meshes.len(), time));
        self.slabs.clear();
        for (id, mesh) in &world.meshes {
            let (PrimitiveMesh::Box { half_extents: half }, Some(tf)) = (*mesh, world.transforms.get(id)) else {
                continue;
            };
            let name = world.names.get(id).map_or("", |n| n.0.as_str());
            let stairs = name.starts_with("stairs_");
            // A long stride on a stair lands four steps higher. Anything else so far off is furniture.
            let reach = if stairs || name.contains("floor") { 0.85 } else { 0.30 };
            if stairs || (half.y < 0.03 && half.x.min(half.z) > 0.35) {
                self.slabs.push((tf.position + Vec3::Y * half.y, tf.rotation.inverse(), half, reach));
            }
        }
    }

    /// Height of the highest slab under `at`, above `at` itself. 0 where there is none.
    pub fn under(&self, at: Vec3) -> f32 {
        self.slabs
            .iter()
            .filter(|(top, _, half, reach)| {
                let d = (at - *top).abs();
                d.y < *reach && d.x.max(d.z) < half.x + half.z
            })
            .filter(|(top, turn, half, _)| {
                let d = *turn * (at - *top);
                d.x.abs() <= half.x && d.z.abs() <= half.z
            })
            .map(|(top, ..)| top.y - at.y)
            .reduce(f32::max)
            .unwrap_or(0.0)
    }
}

/// Free space around one body in its own units.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Room {
    pub left: Option<f32>,
    pub right: Option<f32>,
    pub ahead: Option<f32>,
    /// Height of whatever hangs overhead.
    pub over: Option<f32>,
}

impl Room {
    pub fn around(walls: &Walls, tf: &Transform3D, turned: bool, size: f32, kind: Kind) -> Self {
        let front = tf.rotation * if turned { Vec3::NEG_Z } else { Vec3::Z };
        let left = Vec3::Y.cross(front);
        let chest = tf.position + Vec3::Y * if kind == Kind::Drone { 0.45 } else { 0.9 } * size;
        let probe = |dir: Vec3, reach: f32| walls.probe(chest, dir, reach * size).map(|d| d / size);
        let over = (kind == Kind::Stalker)
            .then(|| {
                [0.0, 0.7]
                    .into_iter()
                    .filter_map(|z| walls.probe(chest + front * z, Vec3::Y, 2.6 * size))
                    .reduce(f32::min)
                    .map(|d| d / size + 0.9)
            })
            .flatten();
        Self {
            left: probe(left, 0.95),
            right: probe(-left, 0.95),
            ahead: probe(front, 1.1),
            over,
        }
    }
}

/// Smoothed state of everything in this file.
#[derive(Clone, Debug, Default)]
pub(super) struct Motion {
    /// Lean into a turn; positive is left.
    pub bank: f32,
    /// Forward lean from speeding up, backward from braking.
    pub surge: Spring,
    /// Foot that goes ahead while braking.
    lead: usize,
    /// Breath as a running phase, so its rate can change freely.
    pub lungs: f64,
    pub fear: f32,
    chased: f32,
    /// Side of the shoulder to look over.
    behind: f32,
    dodge: f32,
    /// Hand or shoulder on a wall, per side, and how far the wall is.
    touch: [f32; 2],
    wall: [f32; 2],
    claw: f32,
    squeeze: f32,
    duck: f32,
    /// Blade and lantern put away.
    pub stow: [f32; 2],
    /// Last turn of the blade, and whether it still lags behind.
    pub blade: Option<(Quat, bool)>,
    pub arms: Arms,
    pub gesture: Option<(Gesture, f32)>,
    pub carried: Option<Carried>,
    /// How long this body has had nothing to do, as a weight.
    idle: f32,
}

/// What the arms do and where they were, to ease from one thing to the next.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Arms {
    pub doing: Option<(Activity, [Option<Item>; 2], bool)>,
    pub last: Option<[ArmPose; 2]>,
    pub from: Option<[ArmPose; 2]>,
    pub since: f32,
}

/// Smooth curve through `(time, value)` points with given slopes at both ends.
fn curve(t: f32, k: &[(f32, f32)], ends: [f32; 2]) -> f32 {
    let n = k.len();
    let slope = |i: usize| match i {
        0 => ends[0],
        i if i == n - 1 => ends[1],
        i => (k[i + 1].1 - k[i - 1].1) / (k[i + 1].0 - k[i - 1].0),
    };
    let i = (1..n - 1).take_while(|i| t >= k[*i].0).count();
    let (a, z) = (k[i], k[i + 1]);
    let w = z.0 - a.0;
    let u = ((t - a.0) / w).clamp(0.0, 1.0);
    let (u2, u3) = (u * u, u * u * u);
    (2.0 * u3 - 3.0 * u2 + 1.0) * a.1
        + (u3 - 2.0 * u2 + u) * w * slope(i)
        + (3.0 * u2 - 2.0 * u3) * z.1
        + (u3 - u2) * w * slope(i + 1)
}

/// The leg in the air while running: heel to the seat, knee up and through, then reaching down.
/// `t` runs from toe-off to touch-down, `half` is half the ground contact. Returns distance ahead
/// of the hip, clearance and pitch.
pub(super) fn running_leg(t: f32, half: f32, fast: f32) -> (f32, f32, f32) {
    let z = curve(
        t,
        &[(0.0, -half), (0.24, -half - 0.10 - 0.06 * fast), (0.50, -0.10), (0.76, 0.30 + 0.16 * fast), (1.0, half)],
        [-1.2, -0.7],
    );
    let y = curve(
        t,
        &[(0.0, 0.0), (0.24, 0.15 + 0.27 * fast), (0.50, 0.20 + 0.25 * fast), (0.76, 0.13 + 0.17 * fast), (1.0, 0.0)],
        [0.3, -0.5],
    );
    let pitch = curve(t, &[(0.0, 0.90), (0.24, 1.20), (0.50, 0.80), (0.76, 0.12), (1.0, -0.06)], [1.5, 0.0]);
    (z, y.max(0.0), pitch)
}

/// Runner's speeds at which a jog turns into a sprint.
pub(super) fn sprint_of(speed: f32) -> f32 {
    smooth(4.3, 5.7, speed)
}

impl ActorAnimator {
    /// Shows an action. Asking again for a repeating one keeps it going; asking for another
    /// replaces the current one.
    pub fn play(&mut self, id: EntityId, gesture: Gesture) {
        self.asked.insert(id, gesture);
    }

    /// Puts something into a character's hand, or takes it away.
    pub fn carry(&mut self, id: EntityId, thing: Option<Carried>) {
        match thing {
            Some(t) => self.carried.insert(id, t),
            None => self.carried.remove(&id),
        };
    }

    /// Starts the actions that belong to new events. Call it before `update` with everything the
    /// session keeps; events seen before are skipped, and so is all that happened before the
    /// first call.
    pub fn hear<'a>(&mut self, world: &World, events: impl IntoIterator<Item = &'a VisualEvent>) {
        let player = world.primary_player();
        let body = player.and_then(|id| world.transforms.get(&id));
        let me = body.map(|t| t.position);
        let mut newest = self.last_event;
        let events: Vec<_> = events.into_iter().collect();
        // A door that gives way to a monster, or is hammered by one, is not the hero's work.
        let forced = |at: Vec3| {
            events.iter().any(|e| e.kind == VisualEventKind::DoorSmashed && e.position.distance(at) < 0.5)
                || world.monsters.iter().any(|(id, m)| {
                    m.alive
                        && !m.brain.dormant
                        && world.transforms.get(id).is_some_and(|t| t.position.distance(at) < 3.0)
                })
        };
        for &e in &events {
            // Sequence numbers may wrap.
            let new = self.last_event.is_some_and(|last| e.seq != last && e.seq.wrapping_sub(last) < u32::MAX / 2);
            newest = Some(newest.map_or(e.seq, |n| if e.seq.wrapping_sub(n) < u32::MAX / 2 { e.seq } else { n }));
            let (true, Some(id), Some(me)) = (new, player, me) else {
                continue;
            };
            let ahead = body.is_some_and(|t| (t.rotation * Vec3::NEG_Z).dot(e.position - me) > 0.0);
            let close = ahead && me.distance(e.position) < 2.6 && !forced(e.position);
            let fast = world.velocities.get(&id).is_some_and(|v| v.0.length() > 3.0);
            let gesture = match e.kind {
                VisualEventKind::BellThrown => Gesture::ThrowBell,
                VisualEventKind::PickUp => Gesture::PickUp,
                VisualEventKind::Pour => Gesture::PourOil,
                VisualEventKind::TurnKey => Gesture::TurnKey,
                VisualEventKind::PushHeavy => Gesture::PushHeavy,
                VisualEventKind::HelpUp => Gesture::HelpUp,
                VisualEventKind::Thank => {
                    // Whoever stands there says it, not the hero.
                    let near = world
                        .npcs
                        .keys()
                        .filter_map(|n| Some((*n, world.transforms.get(n)?.position.distance(e.position))))
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((npc, _)) = near.filter(|n| n.1 < 1.0) {
                        self.play(npc, Gesture::Thank);
                    }
                    continue;
                }
                VisualEventKind::Ignite if me.distance(e.position) < 6.0 => Gesture::Ignite,
                VisualEventKind::DoorOpened | VisualEventKind::DoorSlam if close && fast => Gesture::ShoulderDoor,
                VisualEventKind::DoorOpened | VisualEventKind::DoorSlam if close => Gesture::OpenDoor,
                VisualEventKind::PlayerHurt { from } => {
                    self.blows.insert(id, me - from);
                    continue;
                }
                VisualEventKind::DoorSmashed => {
                    // Whoever tall stands next to it has just torn it off.
                    let culprit = world.monsters.iter().find(|(id, m)| {
                        m.alive
                            && m.kind == uc_core::MonsterKind::Stalker
                            && world.transforms.get(id).is_some_and(|t| t.position.distance(e.position) < 4.5)
                    });
                    if let Some((id, _)) = culprit {
                        self.asked.insert(*id, Gesture::TearDoor);
                        self.ripped.insert(*id);
                    }
                    continue;
                }
                _ => continue,
            };
            self.asked.insert(id, gesture);
        }
        // With nothing kept yet, the very first event still counts as new.
        self.last_event = Some(newest.unwrap_or(0));
    }

    /// Stride of the primary player, for camera bob and footstep sounds. `None` before the
    /// first [`ActorAnimator::update`].
    pub fn player_step(&self) -> Option<StepPhase> {
        let a = self.actors.get(&self.player?)?;
        let speed = a.velocity.length();
        Some(StepPhase {
            phase: (a.phase * 2.0).fract(),
            left: a.phase < 0.5,
            walk: smooth(0.12, 0.9, speed) * (1.0 - a.seated),
            sprint: sprint_of(speed),
            tired: a.tired,
        })
    }

    /// Starts the actions that can be read off the world.
    pub(super) fn notice_actions(&mut self, world: &World) {
        let Some(pid) = world.primary_player() else {
            return;
        };
        self.player = Some(pid);
        let Some(at) = world.transforms.get(&pid).map(|t| t.position) else {
            return;
        };
        let near = |id: &EntityId, reach: f32| {
            world.transforms.get(id).is_some_and(|t| t.position.distance(at) < reach)
        };
        let bells: BTreeSet<_> = world.bell_decoys.keys().copied().collect();
        let oil: BTreeMap<_, _> = world.oil_pools.iter().map(|(id, o)| (*id, o.ignited)).collect();
        let loot: BTreeSet<_> = world
            .remnant_pickups
            .iter()
            .filter(|(id, r)| !r.collected && near(id, 3.0))
            .map(|(id, _)| *id)
            .collect();
        if let Some((old_bells, old_oil, old_loot)) = &self.seen {
            let mut start = None;
            if old_loot.iter().any(|id| world.remnant_pickups.get(id).is_none_or(|r| r.collected)) {
                start = Some(Gesture::PickUp);
            }
            if oil.keys().any(|id| !old_oil.contains_key(id) && near(id, 4.0)) {
                start = Some(Gesture::PourOil);
            }
            if oil.iter().any(|(id, lit)| *lit && old_oil.get(id) == Some(&false) && near(id, 5.0)) {
                start = Some(Gesture::Ignite);
            }
            if bells.iter().any(|id| !old_bells.contains(id) && near(id, 3.5)) {
                start = Some(Gesture::ThrowBell);
            }
            if let Some(g) = start {
                self.asked.entry(pid).or_insert(g);
            }
        }
        self.seen = Some((bells, oil, loot));
    }
}

impl Actor {
    pub(super) fn begin(&mut self, g: Gesture) {
        match &mut self.mv.gesture {
            Some((now, t)) if *now == g && g.repeats() => *t = t.min((g.length() - 0.45).max(0.12)),
            // The same action reported twice is one action.
            Some((now, t)) if *now == g && *t < 0.35 => {}
            now => *now = Some((g, 0.0)),
        }
    }

    /// What the hands hold right now, actions included.
    pub(super) fn in_hands(&self) -> [Option<Item>; 2] {
        match self.mv.gesture {
            Some((Gesture::PourOil, _)) => [None, Some(Item::OilCan)],
            Some((Gesture::Ignite, t)) if (0.36..Gesture::Ignite.beat() + 0.04).contains(&t) => [None, Some(Item::Match)],
            Some((Gesture::TurnKey, _)) => [Some(Item::Key), None],
            Some((Gesture::PushHeavy | Gesture::HelpUp, _)) => [None; 2],
            _ => match self.mv.carried {
                Some(Carried::Fuse) if self.holding[0].is_none() => [Some(Item::Fuse), self.holding[1]],
                Some(Carried::Key) if self.holding[0].is_none() => [Some(Item::Key), self.holding[1]],
                _ => self.holding,
            },
        }
    }

    pub(super) fn settle_motion(&mut self, s: &Sense, dt: f32) {
        if let Some((g, t)) = &mut self.mv.gesture {
            *t += dt;
            if *t >= g.length() {
                self.mv.gesture = None;
            }
        }
        let speed = self.velocity.length();
        let d = s.threat.map(|t| s.to_rig(t.at - s.tf.position));
        let far = d.map_or(NEVER, |d| d.length());
        let human = !self.kind.is_monster();
        let on = |c: bool| if c { 1.0 } else { 0.0 };
        let gesture = self.mv.gesture.map(|(g, _)| g);
        let stowed = self.seat || self.seated > 0.35 || self.holding[1].is_some() && self.act != Activity::Stare;
        let crouch = self.crouch;
        let mv = &mut self.mv;
        // Fear comes at once and leaves slowly.
        let fear = if human { 1.0 - smooth(3.0, 13.0, far) } else { 0.0 };
        let tau = if fear > mv.fear { 0.35 } else { 2.5 };
        approach(&mut mv.fear, fear, tau, dt);
        let chased = human && s.threat.is_some_and(|t| t.chasing) && d.is_some_and(|d| d.z < 0.0);
        approach(&mut mv.chased, on(chased), 0.4, dt);
        if let Some(d) = d.filter(|d| d.x.abs() > 0.4) {
            approach(&mut mv.behind, d.x.signum(), 0.3, dt);
        }
        let ducks = s.player.is_some() && s.threat.is_some_and(|t| t.swinging) && far < 3.0 && d.is_some_and(|d| d.z > 0.0);
        approach(&mut mv.dodge, on(ducks), if ducks { 0.09 } else { 0.22 }, dt);
        let rate = mix(1.6, 4.6, self.tired.max(0.75 * mv.fear)) + 0.5 * smooth(2.5, 6.0, speed);
        mv.lungs = (mv.lungs + (rate * dt) as f64).rem_euclid(1000.0 * TAU as f64);
        mv.surge.step(0.0, 60.0, 9.0, dt.min(4.0));

        let busy = speed > 0.3 || self.since_hit < 3.0 || crouch > 0.3 || gesture.is_some() || self.since_strike < 4.0 || self.act != Activity::Free;
        let rest = on(!busy && self.interest < 0.4) * (1.0 - mv.fear);
        let tau = if rest > mv.idle { 1.6 } else { 0.15 };
        approach(&mut mv.idle, rest, tau, dt);

        // Creeping along a wall, or pressed to it in fear.
        let quiet = on(s.player.is_some()) * (1.0 - smooth(2.2, 3.4, speed)) * smooth(0.25, 0.6, crouch.max(mv.fear));
        for (i, wall) in [s.room.left, s.room.right].into_iter().enumerate() {
            let other = [s.room.right, s.room.left][i];
            let nearer = wall.is_some_and(|w| other.is_none_or(|o| w <= o));
            let w = wall.map_or(0.0, |w| 1.0 - smooth(0.62, 0.90, w));
            approach(&mut mv.touch[i], w * quiet * on(nearer && gesture.is_none()), 0.16, dt);
            if let Some(w) = wall {
                approach(&mut mv.wall[i], w, 0.08, dt);
            }
        }

        let awake = s.monster.filter(|m| m.alive).is_some_and(|m| {
            m.brain.attack_windup <= 0.0
                && m.brain.attack_recovery <= 0.0
                && m.stagger_timer <= 0.0
                && matches!(m.alert, AlertState::Searching | AlertState::Chasing | AlertState::Suspicious)
        });
        let drone = self.kind == Kind::Drone;
        let at_door = drone && awake && speed < 0.5 && s.room.ahead.is_some_and(|d| d < 0.95);
        approach(&mut mv.claw, on(at_door || gesture == Some(Gesture::Scratch)), 0.14, dt);
        let tight = drone && s.room.left.zip(s.room.right).is_some_and(|(l, r)| l + r < 1.05);
        approach(&mut mv.squeeze, on(tight || gesture == Some(Gesture::Squeeze)), 0.14, dt);
        let low = s.room.over.map_or(0.0, |h| (3.12 - h).clamp(0.0, 1.35));
        let tau = if low > mv.duck { 0.16 } else { 0.30 };
        approach(&mut mv.duck, low, tau, dt);

        let away = match gesture {
            Some(Gesture::PourOil | Gesture::Ignite | Gesture::PushHeavy) => [1.0, 1.0],
            Some(Gesture::OpenDoor | Gesture::PickUp | Gesture::TurnKey | Gesture::HelpUp) => [1.0, 0.0],
            Some(Gesture::ThrowBell) => [0.0, 1.0],
            _ => {
                let both = on(stowed || matches!(self.act, Activity::Cower | Activity::Serve));
                [both.max(on(mv.carried.is_some())), both]
            }
        };
        for i in 0..2 {
            // Put away in a hurry, taken out again without one.
            let tau = if gesture.is_some() && away[i] > mv.stow[i] { 0.07 } else { 0.15 };
            approach(&mut mv.stow[i], away[i], tau, dt);
        }
    }

    /// Reacts to a change of speed. `accel` is the change since the last frame in rig space.
    pub(super) fn feel_push(&mut self, accel: Vec3, dt: f32) {
        let k = if self.kind.is_monster() { 0.3 } else { 1.0 };
        self.mv.surge.v += accel.z * 0.70 * k;
        let turn = (accel.x / dt / 9.81).clamp(-1.2, 1.2) * smooth(1.5, 4.5, self.velocity.length());
        approach(&mut self.mv.bank, (turn * 0.26 * k).clamp(-0.30, 0.30), 0.13, dt);
        if self.velocity.length() > 1.0 {
            self.mv.lead = usize::from(self.phase >= 0.5);
        }
    }

    /// Lean into turns, push-off, braking steps: everything that speed does to a body.
    pub(super) fn pose_inertia(&self, p: &mut Pose, walk: f32) {
        let tall = p.piv(b::PELVIS).y;
        let bank = self.mv.bank;
        let over = bank.tan() * tall * 0.75;
        p.shift.x += over;
        for f in &mut p.feet {
            // A leg in the air goes with the hips; the other one stays where it stands.
            f.at.x += over * smooth(0.02, 0.18, f.lift);
        }
        p.torso = Quat::from_rotation_z(-bank * 0.9) * p.torso;
        p.head *= Quat::from_rotation_z(bank * 0.6);
        let surge = self.mv.surge.x.clamp(-0.36, 0.34);
        p.torso = Quat::from_rotation_x(surge * 0.75) * p.torso;
        p.look(0.0, -surge * 0.5, 0.0);
        p.shift.z += surge * 0.24 * tall;
        p.shift.y -= 0.10 * surge.abs() * tall;
        if self.kind.is_monster() {
            return;
        }
        // Digs a heel in, the other foot catches up in a short hop.
        let brake = smooth(0.03, 0.20, -surge) * (1.0 - walk);
        if brake > 0.0 {
            let (ahead, after) = (self.mv.lead, 1 - self.mv.lead);
            p.feet[ahead].at.z += 0.30 * brake;
            p.feet[ahead].pitch -= 0.22 * brake;
            p.feet[after].at.z -= 0.06 * brake;
            p.feet[after].lift += 0.06 * (PI * brake).sin();
            p.shift.y -= 0.06 * brake;
            for i in 0..2 {
                let sd = [1.0, -1.0][i];
                p.hands[i] += Vec3::new(sd * 0.07, 0.07, 0.12) * brake;
            }
        }
    }

    /// Arms, shoulders and head of a runner. Replaces the arms of the calmer gaits by `p.run`.
    pub(super) fn pose_runner(&self, p: &mut Pose, forward: f32) {
        let run = p.run * smooth(0.5, 2.0, forward);
        if run < 0.01 {
            return;
        }
        let fast = sprint_of(forward);
        let worn = self.tired;
        let sw = p.swing;
        let step = (TAU * 2.0 * self.phase).sin();
        // The whole body leans from the ankles; the back stays fairly straight.
        let lean = (0.07 + 0.15 * fast) * (1.0 + 0.35 * worn);
        p.shift.z += lean * p.piv(b::PELVIS).y * run;
        p.bend_torso((0.10 + 0.17 * fast + 0.10 * worn) * run, 0.0, 0.0);
        // Shoulders against hips.
        let twist = (0.08 + 0.17 * fast) * sw * run;
        p.torso = Quat::from_rotation_y(twist) * p.torso;
        p.hips = Quat::from_rotation_y(-0.12 * fast * sw * run) * p.hips * Quat::from_rotation_z(0.05 * fast * sw * run);
        // Eyes on the way, whatever the shoulders do; a tired head nods and rolls.
        p.look(
            -(twist + 0.15 * sw * run) * 0.9,
            -(0.15 + 0.22 * fast) * run + 0.13 * worn * run * step,
            0.13 * worn * run * sw,
        );
        p.shift.x += 0.035 * worn * run * sw;
        let drop = 0.13 * worn;
        let reach = (0.17 + 0.13 * fast) * (1.0 - 0.35 * worn);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            // The left arm goes back with the left leg forward.
            let beat = -sd * sw;
            // Lantern hand: same rhythm, held a little farther out and lower.
            let lamp = if self.kind == Kind::Hero && i == 1 { 1.0 } else { 0.0 };
            let hand = Vec3::new(
                sd * (0.215 + 0.105 * lamp - 0.05 * beat.max(0.0) * (1.0 - 0.6 * lamp) + 0.05 * lamp * (-beat).max(0.0)),
                1.13 - drop - 0.05 * lamp + (0.10 + 0.07 * fast) * beat * (1.0 - 0.35 * lamp),
                0.10 + 0.04 * lamp + reach * beat * (1.0 - 0.25 * lamp),
            );
            p.hands[i] = p.hands[i].lerp(hand, run);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd * (0.40 + 0.3 * worn), -0.35, -1.0), run);
            p.hand_turn[i] = p.hand_turn[i].slerp(Quat::from_rotation_x(-0.15 * beat), run * (1.0 - lamp));
        }
        // Over the shoulder and back to the road.
        let glance = self.mv.chased * self.now_and_then(2.7, 0.34, 100) * run;
        self.glance_back(p, glance);
    }

    fn glance_back(&self, p: &mut Pose, k: f32) {
        let side = if self.mv.behind == 0.0 { 1.0 } else { self.mv.behind };
        p.torso = Quat::from_rotation_y(0.45 * side * k) * p.torso;
        p.look(1.05 * side * k, 0.10 * k, -0.10 * side * k);
    }

    /// Breath, nerves, walls and blows. For people only.
    pub(super) fn pose_nerves(&self, s: &Sense, p: &mut Pose, walk: f32) {
        let mv = &self.mv;
        let scared = mv.fear * (1.0 - self.seated);
        let still = 1.0 - walk;
        if scared > 0.01 {
            let breath = mv.lungs.sin() as f32;
            let calm = 1.0 - p.run;
            p.bend_torso((0.05 + 0.022 * breath) * scared * calm, 0.0, 0.0);
            p.shift.y -= 0.025 * scared * calm;
            for hand in &mut p.hands {
                hand.y += (0.020 + 0.012 * breath) * scared * calm;
            }
            // Quick looks to both sides, mostly while standing or creeping.
            let nervous = scared * calm * (1.0 - 0.6 * walk) * (1.0 - mv.dodge);
            p.look(0.50 * nervous * self.twitch(0.9, 101) * self.now_and_then(3.3, 0.6, 102), 0.0, 0.0);
        }
        if s.player.is_some() {
            self.pose_wall(p, still);
        }
        if mv.dodge > 0.01 {
            // Weight on the back foot, chin away, arms between the face and the claws.
            let k = mv.dodge;
            p.shift += Vec3::new(0.0, -0.09, -0.17) * k;
            p.bend_torso(-0.24 * k, -0.18 * k, 0.10 * k);
            p.look(0.12 * k, 0.16 * k, 0.0);
            p.feet[1].at.z -= 0.26 * k * still;
            p.feet[1].lift += 0.05 * (PI * k).sin() * still;
            p.feet[0].at.z += 0.05 * k * still;
            p.hands[0] = p.hands[0].lerp(Vec3::new(0.17, 1.38, 0.34), 0.85 * k);
            // The blade lies across, its back to the forearm.
            p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_y(-1.3) * Quat::from_rotation_x(0.3), k);
            p.hands[1] = p.hands[1].lerp(Vec3::new(-0.33, 1.22, 0.10), 0.75 * k);
        }
        let hurt = self.since_hit;
        if hurt < 1.0 {
            // Knocked off balance, two quick steps to find it again.
            let k = keys(hurt, &[(0.0, 0.0), (0.06, 1.0), (0.24, 0.85), (0.95, 0.0)]);
            let catch = |from: f32| (PI * ((hurt - from) / 0.24).clamp(0.0, 1.0)).sin();
            p.shift += self.kick * Vec3::new(0.20, 0.0, 0.24) * k - Vec3::Y * 0.17 * k;
            p.bend_torso((0.36 - 0.10 * self.kick.z) * k, 0.55 * self.kick.x * k + 0.25 * k, -0.40 * self.kick.x * k);
            p.look(-0.3 * k * self.kick.x, 0.28 * k, 0.22 * k);
            for i in 0..2 {
                let sd = [1.0, -1.0][i];
                p.hands[i] += Vec3::new(sd * 0.22, [0.08, 0.24][i], [-0.10, 0.06][i]) * k;
                p.feet[i].at += self.kick * [0.12, 0.38][i] * k * still;
                p.feet[i].lift += 0.10 * catch(0.02 + 0.22 * i as f32) * still;
            }
        }
    }

    fn pose_wall(&self, p: &mut Pose, still: f32) {
        for i in 0..2 {
            let k = self.mv.touch[i];
            if k < 0.01 {
                continue;
            }
            let sd = [1.0, -1.0][i];
            let far = self.mv.wall[i];
            // Weight goes against the wall, the back turns to it a little.
            let lean = (far - 0.34).clamp(0.0, 0.20);
            p.shift.x += sd * lean * 0.75 * k;
            for f in &mut p.feet {
                f.at.x += sd * lean * 0.55 * k;
            }
            p.bend_torso(0.0, -sd * 0.30 * still * k, -sd * 0.14 * k);
            p.look(sd * 0.20 * still * k, 0.0, 0.0);
            if i == 0 {
                // Open palm slides along the wall, the blade hangs from the thumb.
                let height = 1.30 - 0.42 * self.crouch;
                let slide = 0.24 - 0.10 * p.swing;
                let hold = p.torso_frame(Vec3::new(sd * (far - 0.045), height, slide));
                p.hands[0] = p.hands[0].lerp(hold, k);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(0.5, -1.0, -0.2), k);
                p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_x(-1.1), k);
            } else {
                // The lantern is pulled in, out of the wall.
                p.hands[1] = p.hands[1].lerp(Vec3::new(-0.13, 1.06, 0.31), k);
                p.elbows[1] = p.elbows[1].lerp(Vec3::new(-0.5, -1.0, -0.3), k);
            }
        }
    }

    /// The current one-off action of a person.
    pub(super) fn pose_gesture(&self, p: &mut Pose) {
        let Some((g, t)) = self.mv.gesture else {
            return;
        };
        let end = g.length();
        let w = smooth(0.0, 0.12, t) * (1.0 - smooth(end - 0.28, end, t));
        let key = |k: &[(f32, f32)]| keys(t, k) * w;
        match g {
            Gesture::OpenDoor => {
                let push = key(&[(0.0, 0.0), (0.33, 0.0), (0.70, 1.0), (1.05, 1.0)]);
                p.shift.z += 0.10 * push + 0.03 * w;
                p.bend_torso(0.10 * w + 0.10 * push, -0.30 * push, 0.0);
                // The head comes round the edge first.
                p.look(-0.25 * push, 0.10 * w - 0.10 * push, 0.16 * push);
                let handle = Vec3::new(0.12 + 0.10 * push, 1.03, 0.50 + 0.12 * push);
                let hand = p.torso_frame(handle);
                p.hands[0] = p.hands[0].lerp(hand, w);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(0.7, -0.8, -0.3), w);
                let turn = key(&[(0.0, 0.0), (0.20, 0.0), (0.33, 1.0), (0.6, 0.3)]);
                p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_z(-0.7 * turn) * Quat::from_rotation_x(-0.5), w);
                p.feet[0].at.z += 0.16 * w;
            }
            Gesture::ShoulderDoor => {
                // Draws back, lands with the left shoulder, bounces, stumbles through.
                let hit = keys(t, &[(0.0, 0.0), (0.16, -0.60), (0.30, 1.25), (0.40, 0.80), (0.55, 1.05), (0.95, 0.0)]);
                let ahead = hit.max(0.0);
                p.shift.z += 0.30 * hit;
                p.shift.y -= 0.07 + 0.06 * ahead * w;
                p.bend_torso(0.34 * ahead - 0.06 * w, -0.85 * w * (0.4 + 0.6 * ahead), -0.16 * ahead);
                p.look(0.62 * w, 0.18 * ahead, 0.0);
                p.feet[0].at.z += 0.34 * ahead;
                p.feet[0].lift += 0.12 * (PI * smooth(0.12, 0.31, t)).sin();
                p.feet[1].at.z -= 0.16 * w;
                p.feet[1].pitch += 0.45 * ahead;
                p.hands[0] = p.hands[0].lerp(Vec3::new(0.10, 1.12, 0.17), w);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, -0.5, 0.2), w);
                p.hands[1] = p.hands[1].lerp(Vec3::new(-0.34, 1.06, -0.02), w);
            }
            Gesture::PickUp => {
                let down = key(&[(0.0, 0.0), (0.38, 1.0), (0.52, 1.0), (0.90, 0.0)]);
                p.shift.y -= 0.40 * down;
                p.shift.z -= 0.05 * down;
                p.bend_torso(0.72 * down, -0.12 * down, 0.0);
                p.look(0.0, 0.22 * down, 0.0);
                p.feet[0].at.z += 0.16 * down;
                p.feet[1].at.z -= 0.20 * down;
                p.feet[1].pitch += 0.60 * down;
                let floor = p.torso_frame(Vec3::new(0.10, 0.17, 0.42));
                // Then into the pocket.
                let pocket = Vec3::new(0.215, 0.98, 0.10);
                let to = floor.lerp(pocket, smooth(0.52, 0.80, t));
                p.hands[0] = p.hands[0].lerp(to, w);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(0.9, -0.2, -0.5), w);
            }
            Gesture::PourOil => {
                // Backs away in a crouch and swings the can from side to side.
                let side = (self.clock * 3.4).sin() as f32;
                let gulp = (self.clock * 11.0).sin() as f32;
                p.shift.y -= 0.13 * w;
                p.bend_torso(0.42 * w, 0.24 * side * w, 0.0);
                p.look(-0.12 * side * w, 0.20 * w, 0.0);
                p.feet[0].at.x += 0.05 * w;
                p.feet[1].at.x -= 0.05 * w;
                let can = p.torso_frame(Vec3::new(-0.02 + 0.15 * side, 0.80 + 0.008 * gulp, 0.46));
                p.hands[1] = p.hands[1].lerp(can, w);
                p.hands[0] = p.hands[0].lerp(can + Vec3::new(0.17, -0.10, -0.03), w);
                p.elbows = [p.elbows[0].lerp(Vec3::new(1.0, -0.2, -0.4), w), p.elbows[1].lerp(Vec3::new(-1.0, 0.1, -0.4), w)];
            }
            Gesture::Ignite => {
                let strike = key(&[(0.0, 0.0), (0.20, 0.0), (0.27, -1.0), (0.36, 1.0), (0.55, 0.0)]);
                let drop = key(&[(0.0, 0.0), (0.50, 0.0), (0.78, 1.0), (0.92, 0.3), (1.35, 0.0)]);
                // The flash: turns away, forearm over the eyes.
                let flash = key(&[(0.0, 0.0), (0.80, 0.0), (0.94, 1.0), (1.35, 0.8)]);
                p.shift.y -= 0.20 * drop + 0.05 * w;
                p.shift.z += 0.08 * drop - 0.13 * flash;
                p.bend_torso(0.16 * w + 0.40 * drop - 0.38 * flash, 0.35 * flash, 0.0);
                p.look(-0.15 * flash, 0.20 * (w - flash) + 0.15 * flash, 0.0);
                p.feet[1].at.z -= 0.18 * (drop + flash).min(1.0);
                p.feet[0].at.z += 0.12 * drop;
                let close = Vec3::new(-0.045 + 0.075 * strike, 1.21, 0.27);
                let low = p.torso_frame(Vec3::new(-0.06, 0.52, 0.62));
                p.hands[1] = p.hands[1].lerp(close.lerp(low, drop), w);
                let shield = p.at_face(Vec3::new(0.02, 1.60, 0.24));
                p.hands[0] = p.hands[0].lerp(Vec3::new(0.055, 1.20, 0.26).lerp(shield, flash), w);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, -0.2, 0.2), w);
            }
            Gesture::ThrowBell => {
                // The bell is in the air almost at once, so the wind-up is a flick and the
                // follow-through carries the weight.
                let u = keys(t, &[(0.0, 0.0), (0.09, -1.0), (0.20, 1.0), (0.42, 1.25), (0.75, 0.0)]);
                let out = u.max(0.0);
                p.hips = Quat::from_rotation_y(0.38 * u) * p.hips;
                p.bend_torso(0.24 * out - 0.10 * (-u).max(0.0), 0.72 * u, 0.10 * u);
                p.look(-0.62 * u, -0.05, 0.0);
                p.shift.z += 0.13 * u;
                p.feet[0].at.z += 0.24 * out;
                p.feet[0].lift += 0.08 * (PI * smooth(0.02, 0.18, t)).sin();
                p.feet[1].pitch += 0.55 * out;
                let hand = |x: [f32; 3]| keys(t, &[(0.0, x[0]), (0.09, x[0]), (0.19, x[1]), (0.40, x[2]), (0.75, x[2])]);
                let to = Vec3::new(hand([-0.40, -0.20, 0.10]), hand([1.60, 1.66, 0.98]), hand([-0.28, 0.46, 0.33]));
                p.hands[1] = p.hands[1].lerp(to, smooth(0.0, 0.07, t) * (1.0 - smooth(0.45, 0.75, t)));
                p.elbows[1] = p.elbows[1].lerp(Vec3::new(-1.0, 0.2, -0.4), w);
                p.hands[0] = p.hands[0].lerp(Vec3::new(0.32, 1.22 - 0.2 * out, 0.30 - 0.38 * out), w);
            }
            Gesture::TurnKey => {
                let near = p.torso_frame(Vec3::new(0.04, 1.06, 0.40));
                let slot = key(&[(0.0, 0.0), (0.45, 1.0)]);
                let turn = key(&[(0.0, 0.0), (0.55, 0.0), (0.78, 1.0), (1.0, 1.0), (1.2, 0.0)]);
                // Fumbles for the keyhole first.
                let miss = (1.0 - smooth(0.30, 0.48, t)) * 0.022 * (t * 26.0).sin();
                p.bend_torso(0.24 * w, 0.0, 0.0);
                p.shift.y -= 0.05 * w;
                p.look(-0.05 * w, 0.24 * w, 0.10 * w);
                p.hands[0] = p.hands[0].lerp(near + Vec3::new(miss, miss * 0.6, 0.09 * slot), w);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(0.9, -0.7, -0.3), w);
                p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_z(-1.3 * turn), w);
                // Light close to the lock.
                p.hands[1] = p.hands[1].lerp(p.torso_frame(Vec3::new(-0.24, 1.22, 0.38)), w);
            }
            Gesture::PushHeavy => {
                // Low and long, one leg drives after the other, head between the arms.
                let heave = (self.clock * 4.6).sin() as f32;
                p.shift += Vec3::new(0.0, -0.20 + 0.015 * heave, 0.13 + 0.03 * heave) * w;
                p.bend_torso((0.62 + 0.05 * heave) * w, 0.0, 0.04 * heave * w);
                p.look(0.15 * w * self.drift(0.8, 3.0), -0.18 * w, 0.0);
                p.feet[0].at.z += 0.10 * w;
                p.feet[1].at.z -= 0.42 * w;
                p.feet[1].pitch += 0.75 * w;
                for i in 0..2 {
                    let sd = [1.0, -1.0][i];
                    let flat = p.torso_frame(Vec3::new(sd * 0.21, 1.12 + 0.08 * sd, 0.62));
                    p.hands[i] = p.hands[i].lerp(flat, w);
                    p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, -0.5, -0.2), w);
                    p.hand_turn[i] = p.hand_turn[i].slerp(Quat::from_rotation_x(-1.2), w);
                }
            }
            Gesture::HelpUp => {
                let down = key(&[(0.0, 0.0), (0.45, 1.0), (0.60, 1.0), (1.15, 0.0)]);
                let pull = key(&[(0.0, 0.0), (0.55, 0.0), (1.10, 1.0), (1.30, 1.0), (1.70, 0.0)]);
                p.shift.y -= 0.26 * down;
                p.shift.z -= 0.14 * pull;
                p.bend_torso(0.62 * down - 0.14 * pull, 0.0, 0.0);
                p.look(0.0, 0.10 * down, 0.0);
                p.feet[0].at.z += 0.24 * w;
                p.feet[1].at.z -= 0.18 * w;
                let grip = Vec3::new(0.10, 0.55, 0.62).lerp(Vec3::new(0.13, 1.10, 0.42), pull);
                p.hands[0] = p.hands[0].lerp(p.torso_frame(grip), w);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(0.7, -0.6, -0.5), w);
            }
            Gesture::Thank => {
                let nod = key(&[(0.0, 0.0), (0.35, 0.0), (0.70, 1.0), (1.05, 0.9), (1.50, 0.0)]);
                p.bend_torso(0.24 * nod, 0.0, 0.0);
                p.look(0.0, 0.26 * nod, 0.06 * w);
                p.hands[1] = p.hands[1].lerp(Vec3::new(0.055, 1.300, 0.175), w);
                p.elbows[1] = p.elbows[1].lerp(Vec3::new(-1.0, -0.7, 0.0), w);
            }
            Gesture::LookBack => self.glance_back(p, w),
            _ => {}
        }
    }

    /// One of `count` things to do in this stretch of time, and how far into it the body is.
    /// Every stretch begins and ends with nothing.
    fn pastime(&self, period: f64, count: u32, salt: u32) -> (u32, f32) {
        let x = self.clock / period + hash(salt as i64, self.seed) as f64;
        let slot = x.floor();
        let t = (x - slot) as f32;
        let pick = (hash(slot as i64, self.seed ^ salt) * count as f32) as u32;
        (pick.min(count - 1), smooth(0.08, 0.24, t) * (1.0 - smooth(0.66, 0.84, t)))
    }

    /// What the hero does while the player waits.
    pub(super) fn pose_hero_idle(&self, p: &mut Pose, walk: f32) {
        let quiet = self.mv.idle * (1.0 - walk);
        if quiet < 0.01 {
            return;
        }
        // Weight wanders all the time.
        let lean = self.drift(0.42, 11.0) * quiet;
        p.shift.x += 0.028 * lean;
        p.hips *= Quat::from_rotation_z(-0.04 * lean);
        p.bend_torso(0.0, 0.05 * lean, 0.05 * lean);
        let (pick, k) = self.pastime(6.5, 7, 110);
        let k = k * quiet;
        let slow = (self.clock * 1.3).sin() as f32;
        match pick {
            // Lifts the lantern and looks into the dark on both sides.
            0 => {
                p.hands[1] = p.hands[1].lerp(Vec3::new(-0.26 + 0.10 * slow, 1.44, 0.40), k);
                p.bend_torso(0.03 * k, 0.30 * slow * k, 0.0);
                p.look(0.32 * slow * k, 0.0, 0.0);
            }
            // Turns the blade over and studies the edge.
            1 => {
                p.hands[0] = p.hands[0].lerp(Vec3::new(0.11, 1.17, 0.31), k);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(0.9, -0.7, -0.3), k);
                p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_z(0.7 * slow) * Quat::from_rotation_x(-0.4), k);
                p.look(0.22 * k, 0.34 * k, 0.0);
            }
            // Rolls the shoulders under the pack.
            2 => {
                let roll = (self.clock * 3.1).sin() as f32;
                p.bend_torso(-0.07 * k, 0.0, 0.08 * roll * k);
                p.look(-0.10 * roll * k, -0.06 * k, -0.16 * roll * k);
                p.shift.y += 0.008 * roll * k;
            }
            // Back of the hand over the brow.
            3 => {
                p.hands[0] = p.hands[0].lerp(Vec3::new(0.075 - 0.05 * slow, 1.655, 0.175), k);
                p.elbows[0] = p.elbows[0].lerp(Vec3::new(1.0, -0.3, 0.2), k);
                p.hand_turn[0] = p.hand_turn[0].slerp(Quat::from_rotation_x(0.9), k);
                p.look(0.0, 0.12 * k, 0.0);
            }
            // Listens: head to one side, everything else still.
            4 => {
                let ear = [1.0, -1.0][(self.seed % 2) as usize];
                p.look(0.55 * ear * k, 0.02 * k, 0.24 * ear * k);
                p.bend_torso(0.05 * k, 0.12 * ear * k, 0.0);
            }
            // Rises on the toes, sinks, breathes out.
            5 => {
                p.shift.y += 0.035 * k * slow.max(0.0);
                for f in &mut p.feet {
                    f.pitch += 0.30 * k * slow.max(0.0);
                }
                p.bend_torso(-0.05 * k, 0.0, 0.0);
                p.look(0.0, -0.16 * k, 0.0);
            }
            // Checks what is behind.
            _ => self.glance_back(p, 0.75 * k),
        }
    }

    /// Little things anybody does while standing about, on top of the habit of their trade.
    pub(super) fn pose_small_habits(&self, p: &mut Pose, walk: f32) {
        let quiet = self.mv.idle * (1.0 - walk) * (1.0 - self.interest);
        if quiet < 0.01 || self.holding != [None; 2] || matches!(self.kind, Kind::Jogger | Kind::Watchman) || self.kind.leans_on_pole() {
            return;
        }
        let (pick, k) = self.pastime(9.0, 8, 120);
        let k = k * quiet;
        let beat = (self.clock * 7.0).sin() as f32;
        let scalp = p.at_face(Vec3::new(-0.10, 1.665, -0.080));
        let mut put = |i: usize, to: Vec3, pole: Vec3| {
            p.hands[i] = p.hands[i].lerp(to, k);
            p.elbows[i] = p.elbows[i].lerp(pole, k);
        };
        match pick {
            // Looks at the watch.
            0 => {
                put(0, Vec3::new(0.02, 1.240, 0.270), Vec3::new(1.0, -0.5, -0.1));
                p.look(0.05 * k, 0.34 * k, 0.0);
            }
            // Scratches the back of the head.
            1 => {
                put(1, scalp + Vec3::Y * 0.012 * beat, Vec3::new(-1.0, 0.1, 0.3));
                p.look(-0.10 * k, 0.12 * k, 0.10 * k);
            }
            // Folds the arms.
            2 | 3 => {
                put(0, Vec3::new(0.020, 1.150, 0.195), Vec3::new(1.0, -0.8, 0.0));
                put(1, Vec3::new(-0.020, 1.205, 0.215), Vec3::new(-1.0, -0.8, 0.0));
                p.bend_torso(-0.04 * k, 0.0, 0.0);
            }
            // Hands behind the back, rocking.
            4 => {
                put(0, Vec3::new(0.050, 0.980, -0.200), Vec3::new(1.0, 0.0, -0.6));
                put(1, Vec3::new(-0.050, 1.000, -0.215), Vec3::new(-1.0, 0.0, -0.6));
                p.bend_torso(-0.03 * k, 0.0, 0.0);
            }
            // Waves to somebody across the street.
            5 if self.kind.is_crowd() => {
                put(1, Vec3::new(-0.34 + 0.07 * beat, 1.760, 0.170), Vec3::new(-0.8, -0.8, -0.1));
                p.look(-0.30 * k, -0.06 * k, 0.05 * k);
            }
            _ => p.look(0.45 * k * self.drift(0.9, 12.0), -0.05 * k, 0.0),
        }
    }

    /// Doors, gaps and lintels as monsters see them.
    pub(super) fn pose_prowl(&self, p: &mut Pose, walk: f32) {
        let mv = &self.mv;
        if mv.claw > 0.01 {
            // Reared up against the wood, forelimbs digging in turns, head pressed to the crack.
            let k = mv.claw;
            let t = self.clock as f32 * 17.0;
            p.shift += Vec3::new(0.0, 0.03, 0.10) * k;
            p.bend_torso(-0.42 * k, 0.12 * k * self.twitch(5.0, 103), 0.10 * k * self.twitch(3.0, 104));
            p.look(0.75 * k * self.twitch(2.3, 105), 0.35 * k * self.twitch(1.9, 106), 0.55 * k * self.twitch(2.7, 107));
            // Pauses to listen.
            let dig = 1.0 - self.now_and_then(2.6, 0.30, 108);
            for i in 0..2 {
                let sd = [1.0, -1.0][i];
                let c = (t + i as f32 * PI).sin() * dig;
                p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.15, 0.56 + 0.13 * c, 0.33 + 0.04 * c.abs()), k);
                p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd * 0.9, 0.5, -0.4), k);
            }
            p.jaws = mix(p.jaws, 0.25 + 0.35 * dig * (t * 0.37).sin().max(0.0), k);
        }
        if mv.squeeze > 0.01 {
            // Turned edge-on, one arm first, wriggling.
            let k = mv.squeeze;
            let wave = (self.clock * 9.0).sin() as f32;
            p.shift.y -= 0.05 * k;
            p.bend_torso(0.16 * k, 0.80 * k, 0.20 * k * wave);
            p.hips = Quat::from_rotation_y(0.55 * k) * p.hips;
            p.look(-0.75 * k, -0.15 * k, 0.35 * k * wave);
            p.hands[1] = p.hands[1].lerp(Vec3::new(-0.10, 0.50 + 0.03 * wave, 0.48), k);
            p.hands[0] = p.hands[0].lerp(Vec3::new(0.09, 0.34, -0.20), k);
            for i in 0..2 {
                p.feet[i].at.x *= 1.0 - 0.65 * k;
                p.elbows[i] = p.elbows[i].lerp(Vec3::new([0.1, -0.1][i], 1.0, -0.3), k);
            }
            p.jaws = p.jaws.max(0.35 * k);
        }
        if mv.duck > 0.01 {
            // Knees, then the back, then the neck; a hand on the lintel.
            let k = mv.duck;
            p.shift.y -= 0.34 * k;
            p.shift.z -= 0.14 * k;
            p.bend_torso(0.50 * k, 0.0, 0.05 * k);
            p.look(0.0, -0.45 * k, 0.12 * k);
            let hold = p.torso_frame(Vec3::new(-0.42, 2.10 - 0.3 * k, 0.80));
            p.hands[1] = p.hands[1].lerp(hold, (k * 1.4).min(0.9) * (1.0 - 0.3 * walk));
            p.elbows[1] = p.elbows[1].lerp(Vec3::new(-0.9, 0.6, -0.2), k.min(1.0));
        }
        if let Some((Gesture::TearDoor, t)) = mv.gesture {
            let w = smooth(0.0, 0.15, t) * (1.0 - smooth(1.55, 1.90, t));
            // Feels for the edges, strains, rips, flings it to the right.
            let strain = keys(t, &[(0.0, 0.0), (0.38, 0.0), (0.72, 1.0), (0.80, 0.0)]);
            let rip = keys(t, &[(0.0, 0.0), (0.72, 0.0), (0.90, 1.0), (1.05, 1.0), (1.90, 0.0)]);
            let fling = keys(t, &[(0.0, 0.0), (0.98, 0.0), (1.22, 1.0), (1.45, 1.0), (1.90, 0.0)]);
            let shake = strain * 0.03 * (self.clock * 41.0).sin() as f32;
            p.shift.y -= 0.26 * w * (1.0 - 0.5 * rip);
            p.shift.z += w * (0.22 - 0.05 * strain) - 0.45 * rip;
            p.bend_torso(0.34 * w - 0.50 * rip - 0.10 * strain, -0.95 * fling + shake, 0.20 * fling);
            p.look(0.35 * fling, -0.25 * w, 0.25 * strain);
            p.feet[0].at.z += 0.30 * w;
            p.feet[1].at.z -= 0.34 * w;
            for i in 0..2 {
                let sd = [1.0, -1.0][i];
                let grip = Vec3::new(sd * 0.48 + shake, [1.95, 1.35][i], 0.92);
                let thrown = Vec3::new(sd * 0.40 - 0.35, [1.95, 1.45][i], 0.78);
                p.hands[i] = p.hands[i].lerp(grip.lerp(thrown, rip), w);
                p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, 0.1, -0.4), w);
                p.hand_turn[i] = p.hand_turn[i].slerp(Quat::from_rotation_y(-sd * 0.8), w);
            }
            p.jaws = p.jaws.max(0.9 * rip * (1.0 - fling)).max(0.35 * strain);
        }
    }
}

impl Pose {
    /// Turns a point beside the standing figure into the frame that hands are given in.
    /// Call it after the torso has been posed.
    pub(super) fn torso_frame(&self, at: Vec3) -> Vec3 {
        let base = self.piv(b::TORSO);
        self.torso.inverse() * (at - self.shift - base) + base
    }
}
