//! Ordinary people: they walk their routes on a calm day, and run to the shelters when the
//! Rift opens. Guards make a line, hold it for a while and lose ground.

use uc_core::{Activity, EntityId, FIXED_DT, Quat, Vec3};
use uc_ecs::{Velocity, World};
use uc_nav::{NavAgentProfile, NavGrid};
use uc_world::WorldSpec;

use crate::flat_distance;

/// People further away than this stand still: nobody can see them.
const AWAKE_M: f32 = 130.0;
/// Further away than this they are simply gone after the siren.
const GONE_M: f32 = 110.0;
/// Where people who are safe in a shelter are kept.
pub(crate) const SHELTER_Y: f32 = -60.0;
const NEAR_RIFT_M: f32 = 26.0;
const PATHS_PER_TICK: usize = 2;
const PATH_VISITS: usize = 30_000;
const COWER_S: f32 = 7.0;
/// Guards hold their line this long after they reach it.
const HOLD_S: f32 = 9.0;
/// A dead body carried around keeps this age, so it neither falls again nor fades away.
const CARRIED_BODY_AGE_S: f32 = 1.5;
/// People do not walk through the player.
const POLITE_M: f32 = 1.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mood {
    Calm,
    /// Looks at the sky, then acts.
    Stares,
    Runs,
    Cowers,
    Holds,
    FallsBack,
    Safe,
}

#[derive(Clone, Debug)]
struct Person {
    id: EntityId,
    calm: Activity,
    guard: bool,
    hides: bool,
    pace: f32,
    route: Vec<Vec3>,
    leg: usize,
    /// Time left in a pause, a stare, a cower or on the line.
    wait: f32,
    mood: Mood,
    path: Vec<Vec3>,
    post: Option<Vec3>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Life {
    people: Vec<Person>,
    alarm: bool,
    shelters: Vec<Vec3>,
    lines: [Vec<Vec3>; 2],
    /// The dead Drone two guards drag along: `(monster, guard)`.
    carried: Option<(EntityId, EntityId)>,
}

impl Life {
    pub(crate) fn new(spec: &WorldSpec, world: &mut World) -> Self {
        let find = |name: &str| (world.names.iter()).find_map(|(&id, n)| (n.0 == name).then_some(id));
        let mut people = Vec::new();
        for npc in &spec.npcs {
            let guard = npc.name.starts_with("street_guard") || npc.name.starts_with("street_drag");
            if !(npc.hides_from_siren || guard || !npc.route.is_empty()) {
                continue;
            }
            let Some(id) = find(&npc.name) else { continue };
            let n = people.len();
            let pace = match npc.activity {
                Activity::Sweep => 0.45,
                _ if npc.name.starts_with("street_drag") => 0.8,
                _ => 1.05 + 0.09 * (n % 6) as f32,
            };
            people.push(Person {
                id,
                calm: npc.activity,
                guard,
                hides: npc.hides_from_siren,
                pace,
                route: npc.route.clone(),
                leg: usize::from(npc.route.len() > 1),
                wait: 0.0,
                mood: Mood::Calm,
                path: Vec::new(),
                post: None,
            });
        }
        let carried = find("dragged_drone").zip(find("street_drag_a"));
        if let Some((body, _)) = carried
            && let Some(m) = world.monsters.get_mut(&body)
        {
            uc_ai::kill_monster(m);
            m.brain.dead_for = CARRIED_BODY_AGE_S;
        }
        let mut life = Self {
            people,
            alarm: false,
            shelters: spec.markers("shelter").collect(),
            lines: ["guard_line", "guard_back"].map(|id| spec.markers(id).collect()),
            carried,
        };
        life.carry(world);
        life
    }

    /// The Rift is open: everybody notices, a moment apart.
    pub(crate) fn sound_alarm(&mut self, world: &World, rift: Vec3) {
        if self.alarm {
            return;
        }
        self.alarm = true;
        let mut posts = 0;
        for (i, p) in self.people.iter_mut().enumerate() {
            p.mood = Mood::Stares;
            p.wait = 0.3 + 0.23 * ((i * 7) % 9) as f32;
            p.path.clear();
            if p.guard {
                p.post = self.lines[0].get(posts).copied();
                p.wait = 0.4;
                posts += 1;
            } else if world.transforms[&p.id].position.distance(rift) < NEAR_RIFT_M {
                p.wait *= 0.4;
            }
        }
    }

    /// Everybody is already in a shelter: for scenes that begin after the panic.
    pub(crate) fn evacuate(&mut self, world: &mut World) {
        self.alarm = true;
        for p in &mut self.people {
            if p.hides || p.guard {
                p.mood = Mood::Safe;
                world.transforms.get_mut(&p.id).unwrap().position.y = SHELTER_Y;
                world.velocities.remove(&p.id);
            }
        }
        if let Some((body, _)) = self.carried.take() {
            world.transforms.get_mut(&body).unwrap().position.y = SHELTER_Y;
        }
    }

    /// Whether this person is busy walking, working or fleeing and must not be turned around.
    pub(crate) fn is_busy(&self, id: EntityId) -> bool {
        self.people.iter().any(|p| {
            p.id == id
                && (p.mood != Mood::Calm
                    || !p.route.is_empty()
                    || !matches!(p.calm, Activity::Free | Activity::Chat | Activity::Serve))
        })
    }

    pub(crate) fn step(
        &mut self,
        world: &mut World,
        nav: &NavGrid,
        player: Vec3,
        rift: Vec3,
        talking_to: Option<EntityId>,
    ) {
        let mut budget = PATHS_PER_TICK;
        let shelters = &self.shelters;
        let back = &self.lines[1];
        for (i, p) in self.people.iter_mut().enumerate() {
            let pos = world.transforms[&p.id].position;
            let dist = flat_distance(pos, player);
            let mut goal: Option<(Vec3, f32)> = None;
            let mut look = None;
            let activity = match p.mood {
                Mood::Safe => continue,
                Mood::Calm if dist > AWAKE_M => continue,
                Mood::Calm => {
                    p.wait = (p.wait - FIXED_DT).max(0.0);
                    if p.route.len() > 1 && talking_to != Some(p.id) && p.wait <= 0.0 {
                        let next = p.route[p.leg];
                        let ahead = (next - pos).normalize_or_zero();
                        let in_the_way = dist < POLITE_M && ahead.dot(player - pos) > 0.0;
                        if flat_distance(next, pos) <= 0.25 {
                            p.leg = (p.leg + 1) % p.route.len();
                            if (p.leg + i).is_multiple_of(3) {
                                p.wait = 0.6 + 0.4 * ((p.leg + i) % 4) as f32;
                            }
                        } else if !in_the_way {
                            goal = Some((next, p.pace));
                        }
                    }
                    if talking_to == Some(p.id) && !p.route.is_empty() {
                        look = Some(player);
                    }
                    p.calm
                }
                _ if p.hides && dist > GONE_M => {
                    p.mood = Mood::Safe;
                    world.transforms.get_mut(&p.id).unwrap().position.y = SHELTER_Y;
                    world.velocities.remove(&p.id);
                    continue;
                }
                Mood::Stares => {
                    look = Some(rift);
                    p.wait -= FIXED_DT;
                    if p.wait <= 0.0 && p.guard {
                        p.path = p.post.map_or_else(Vec::new, |at| {
                            nav.find_path_within(pos, at, NavAgentProfile::Human, PATH_VISITS)
                                .unwrap_or_default()
                        });
                        p.wait = HOLD_S + 1.7 * (i % 3) as f32;
                        p.mood = Mood::Holds;
                    } else if p.wait <= 0.0 && budget > 0 {
                        budget -= 1;
                        p.path = way_out(nav, shelters, pos, rift);
                        // Some legs simply refuse, for a while.
                        let frozen = i % 7 == 3 || p.path.is_empty();
                        p.mood = if frozen { Mood::Cowers } else { Mood::Runs };
                        p.wait = COWER_S;
                    }
                    Activity::Stare
                }
                Mood::Cowers => {
                    p.wait -= FIXED_DT;
                    if p.wait <= 0.0 && !p.path.is_empty() {
                        p.mood = Mood::Runs;
                    }
                    Activity::Cower
                }
                Mood::Runs => {
                    while p.path.first().is_some_and(|w| flat_distance(*w, pos) <= 0.4) {
                        p.path.remove(0);
                    }
                    if let Some(&next) = p.path.first() {
                        goal = Some((next, 4.3 + 0.25 * (i % 5) as f32));
                    } else {
                        // Through the door, and the door shuts.
                        p.mood = Mood::Safe;
                        world.transforms.get_mut(&p.id).unwrap().position.y = SHELTER_Y;
                        world.velocities.remove(&p.id);
                        continue;
                    }
                    Activity::Panic
                }
                Mood::Holds | Mood::FallsBack => {
                    while p.path.first().is_some_and(|w| flat_distance(*w, pos) <= 0.4) {
                        p.path.remove(0);
                    }
                    look = Some(rift);
                    if let Some(&next) = p.path.first() {
                        goal = Some((next, 3.6));
                        Activity::Free
                    } else {
                        p.wait -= FIXED_DT;
                        if p.wait <= 0.0 && p.mood == Mood::Holds {
                            p.mood = Mood::FallsBack;
                            if let Some(&at) = back.get(i % back.len().max(1)) {
                                p.path = nav
                                    .find_path_within(pos, at, NavAgentProfile::Human, PATH_VISITS)
                                    .unwrap_or_default();
                            }
                        }
                        // One of them is knocked off his feet and sits this fight out.
                        if p.mood == Mood::FallsBack && i % 3 == 1 {
                            Activity::Down
                        } else {
                            Activity::Fight
                        }
                    }
                }
            };

            let moving = goal.map(|(next, speed)| {
                let to = Vec3::new(next.x - pos.x, 0.0, next.z - pos.z);
                (to.normalize_or_zero(), speed.min(to.length() / FIXED_DT))
            });
            let velocity = moving.map_or(Vec3::ZERO, |(dir, speed)| dir * speed);
            if moving.is_some() || world.velocities.contains_key(&p.id) {
                world.velocities.insert(p.id, Velocity(velocity));
            }
            let tf = world.transforms.get_mut(&p.id).unwrap();
            tf.position += velocity * FIXED_DT;
            let facing = moving.map(|(dir, _)| dir).or(look.map(|at| at - pos));
            if let Some(dir) = facing
                && dir.x.hypot(dir.z) > 1e-3
            {
                let turn = Quat::from_rotation_y((-dir.x).atan2(-dir.z));
                tf.rotation = tf.rotation.slerp(turn, 0.14).normalize();
            }
            if let Some(npc) = world.npcs.get_mut(&p.id) {
                npc.activity = activity;
            }
        }
        self.carry(world);
    }

    /// Keeps the dead Drone behind the guards who drag it. They drop it when the alarm comes.
    fn carry(&mut self, world: &mut World) {
        let Some((body, guard)) = self.carried else {
            return;
        };
        if let Some(m) = world.monsters.get_mut(&body) {
            m.brain.dead_for = CARRIED_BODY_AGE_S;
        }
        if self.alarm {
            return;
        }
        let holder = world.transforms[&guard];
        let tf = world.transforms.get_mut(&body).unwrap();
        // Dragged like a sledge: it follows at arm's length.
        let mut arm = tf.position - holder.position;
        arm.y = 0.0;
        if !(0.05..5.0).contains(&arm.length()) {
            arm = holder.rotation * Vec3::Z;
        }
        tf.position = holder.position + arm.normalize() * 1.25;
        tf.rotation = Quat::from_rotation_y(arm.x.atan2(arm.z));
    }

    pub(crate) fn hash_into(&self, mix: &mut impl FnMut(u64)) {
        mix(u64::from(self.alarm) | u64::from(self.carried.is_some()) << 1);
        for p in &self.people {
            mix(u64::from(p.wait.to_bits()) << 32
                | (p.leg as u64) << 16
                | (p.path.len() as u64 & 0xff) << 8
                | p.mood as u64);
        }
    }
}

/// The way to the nearest shelter that does not lead past the Rift.
fn way_out(nav: &NavGrid, shelters: &[Vec3], pos: Vec3, rift: Vec3) -> Vec<Vec3> {
    let cost = |s: &Vec3| {
        let middle = (*s + pos) / 2.0;
        let toward = (NEAR_RIFT_M - middle.distance(rift)).max(0.0);
        s.distance(pos) + toward * 4.0
    };
    let mut order: Vec<Vec3> = shelters.to_vec();
    order.sort_by(|a, b| cost(a).total_cmp(&cost(b)));
    (order.iter().take(2))
        .find_map(|&s| nav.find_path_within(pos, s, NavAgentProfile::Human, PATH_VISITS))
        .unwrap_or_default()
}
