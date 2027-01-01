//! Players for the guided prologue. They see what the player sees (the goal, the things in the
//! room, the monsters) and press the same keys; the rules are never bent for them.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uc_core::{AlertState, EntityId, FIXED_DT, GameOutcome, HeroBackground, RunSeed, Vec3};
use uc_ecs::InputFrame;
use uc_narrative::DialogueBundle;
use uc_nav::NavAgentProfile;
use uc_world::{TaskDone, WorldSpec};

use super::{PrologueBotReport, PrologueSession};
use crate::flat_distance;

const WORDS_PER_MINUTE: f32 = 200.0;
const LOOK_AROUND_S: f32 = 3.0;

/// How a guided bot plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Knows the way, skips every scene and the small talk.
    Skipper,
    /// Knows the way, but watches the scenes.
    Fast,
    /// Walks, reads every line and half of the notes, looks around in each room, helps people.
    FirstTime,
    /// Strolls upright with the light on, never hides, lures or hits back. Should lose.
    Careless,
}

/// What one guided run took.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GuidedReport {
    pub run: PrologueBotReport,
    /// Minutes spent in parts A to H.
    pub part_minutes: BTreeMap<String, f32>,
    /// Seconds spent on each task, in order of play.
    pub tasks: Vec<(String, f32)>,
    /// Deaths in parts A to H.
    pub deaths: BTreeMap<String, u32>,
    /// Longest stretch between two checkpoints, in seconds.
    pub longest_without_checkpoint_s: f32,
    pub notes_read: usize,
    pub lowest_health: f32,
    pub meters: f32,
}

fn part_of(step: usize, task: &str) -> &'static str {
    match (step, task) {
        (0..=4, _) => "A",
        (5, _) => "B",
        (6, "crouch" | "lantern" | "wait" | "house" | "inside") => "C",
        (6, _) | (7, "back" | "dark" | "spare" | "panel") => "D",
        (7, _) => "E",
        (8 | 9, _) => "F",
        (10, _) => "G",
        _ => "H",
    }
}

fn turn_to(from: Vec3, to: Vec3, yaw: f32) -> f32 {
    let d = (from.x - to.x).atan2(from.z - to.z) - yaw;
    (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

struct Walker {
    path: Vec<Vec3>,
    to: Vec3,
    age: u32,
}

impl Walker {
    /// Steers towards `goal`, opening doors on the way.
    fn go(&mut self, s: &PrologueSession, goal: Vec3, input: &mut InputFrame) {
        let pos = s.player_pos();
        self.age += 1;
        if self.age >= 15 || flat_distance(self.to, goal) > 0.3 {
            self.age = 0;
            self.to = goal;
            let nav = &s.base.nav;
            let free = |at: Vec3| {
                let near = (-3i32..=3).flat_map(|x| (-3i32..=3).map(move |z| (x, z)));
                let mut spots: Vec<Vec3> = near
                    .map(|(x, z)| at + Vec3::new(x as f32, 0.0, z as f32) * 0.5)
                    .filter(|p| !nav.is_blocked(*p, NavAgentProfile::Human))
                    .collect();
                spots.sort_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
                let reach = |p: &Vec3| nav.find_path(pos, *p, NavAgentProfile::Human);
                spots.iter().take(6).find_map(reach)
            };
            let direct = nav.find_path(pos, goal, NavAgentProfile::Human);
            self.path = direct
                .or_else(|| {
                    free(goal).filter(|p| p.last().is_some_and(|e| flat_distance(*e, goal) < 1.6))
                })
                .or_else(|| {
                    let doors = s.base.spec.doors.iter().zip(&s.base.doors);
                    let shut = doors.filter(|(d, now)| {
                        let locked = d.locked.is_some() && !now.unlocked;
                        !now.wants_open && !now.jammed && !locked
                    });
                    let mut shut: Vec<Vec3> = shut.map(|(d, _)| d.closed_box().0).collect();
                    let way = |d: &Vec3| d.distance(pos) + d.distance(goal);
                    shut.sort_by(|a, b| way(a).total_cmp(&way(b)));
                    shut.into_iter().find_map(free)
                })
                .unwrap_or_default();
        }
        while self.path.len() > 1 && flat_distance(self.path[0], pos) <= 0.5 {
            self.path.remove(0);
        }
        // A shut door in front: a hand on it.
        let door = s.base.door_in_reach(pos).is_some_and(|i| {
            let (d, now) = (&s.base.spec.doors[i], &s.base.doors[i]);
            let on_the_way = d.closed_box().0.distance(goal) < pos.distance(goal) + 1.0;
            !now.jammed && (d.locked.is_none() || now.unlocked) && on_the_way
        });
        input.interact |= door && s.base.tick.is_multiple_of(10);
        let Some(&next) = self.path.first() else {
            return;
        };
        if flat_distance(next, pos) > 0.25 {
            let yaw = s.base.world.players[&s.player_id()].yaw;
            input.look_delta[0] = turn_to(pos, next, yaw).clamp(-0.25, 0.25);
            input.move_axis = [0.0, 1.0];
        }
    }
}

/// Plays the guided prologue. `words` counts the words of a locale key, for reading time.
pub fn run_guided_bot(
    spec: &WorldSpec,
    dialogue: &DialogueBundle,
    background: HeroBackground,
    seed: RunSeed,
    max_ticks: u64,
    pace: Pace,
    words: &dyn Fn(&str) -> usize,
) -> GuidedReport {
    run_guided_bot_from(spec, dialogue, background, seed, max_ticks, pace, words, 0)
}

/// The same, starting at story step `from`.
#[allow(clippy::too_many_arguments)]
pub fn run_guided_bot_from(
    spec: &WorldSpec,
    dialogue: &DialogueBundle,
    background: HeroBackground,
    seed: RunSeed,
    max_ticks: u64,
    pace: Pace,
    words: &dyn Fn(&str) -> usize,
    from: usize,
) -> GuidedReport {
    run_guided_bot_watched(
        spec, dialogue, background, seed, max_ticks, pace, words, from, &mut |_| {},
    )
}

/// [`run_guided_bot_from`] that shows the session before every tick, for filming and measuring.
#[allow(clippy::too_many_arguments)]
pub fn run_guided_bot_watched(
    spec: &WorldSpec,
    dialogue: &DialogueBundle,
    background: HeroBackground,
    seed: RunSeed,
    max_ticks: u64,
    pace: Pace,
    words: &dyn Fn(&str) -> usize,
    from: usize,
    watch: &mut dyn FnMut(&PrologueSession),
) -> GuidedReport {
    let mut s = PrologueSession::new(spec.clone(), dialogue.clone(), background, seed);
    let mut audio = uc_audio::HeadlessAudioSink::new();
    if from > 0 {
        s.jump_to_step(from);
    }
    let mut deaths: BTreeMap<String, u32> = BTreeMap::new();
    let careless = pace == Pace::Careless;
    let first = pace == Pace::FirstTime;
    let reading = |key: &str| (words(key) as f32 * 60.0 / WORDS_PER_MINUTE / FIXED_DT) as u32;

    let mut walker = Walker {
        path: Vec::new(),
        to: Vec3::ZERO,
        age: 99,
    };
    let mut parts: BTreeMap<String, f32> = BTreeMap::new();
    let mut tasks: Vec<(String, f32)> = Vec::new();
    let mut read: BTreeSet<String> = BTreeSet::new();
    let mut rooms: BTreeSet<String> = BTreeSet::new();
    let mut chatted_out = false;
    let (mut pause, mut line_left, mut look_left) = (0u32, 0u32, 0u32);
    let mut line = String::new();
    let (mut attempts, mut ticks, mut in_task) = (1u32, 0u64, 0u32);
    let (mut lowest, mut meters) = (1.0f32, 0.0f32);
    let (mut since_save, mut longest) = (0.0f32, 0.0f32);
    let mut saved = (0, String::new());

    while ticks < max_ticks && s.base.outcome != GameOutcome::Victory {
        ticks += 1;
        watch(&s);
        if s.base.outcome == GameOutcome::Defeated {
            let (step, task) = s.story_position().unwrap_or_default();
            *deaths.entry(part_of(step, task).into()).or_default() += 1;
            if attempts >= 6 {
                break;
            }
            attempts += 1;
            let restart = InputFrame {
                restart: true,
                ..Default::default()
            };
            s.step_tick(restart, &mut audio);
            (pause, line_left, look_left) = (0, 0, 0);
            continue;
        }
        let (step, task) = s.story_position().map_or((0, ""), |(n, t)| (n, t));
        let task = task.to_owned();
        *parts.entry(part_of(step, &task).into()).or_default() += FIXED_DT / 60.0;
        let name = format!("{step}:{task}");
        match tasks.last_mut() {
            Some((last, time)) if *last == name => *time += FIXED_DT,
            _ => {
                tasks.push((name, 0.0));
                in_task = 0;
                // A new goal is read before it is followed: goal, card, and what somebody said.
                if let Some(t) = s.current_task().filter(|_| first) {
                    let mut text = reading(&t.goal_key);
                    if !t.keys.is_empty() {
                        text += reading(&format!("tutorial.{}.title", t.id));
                        text += reading(&format!("tutorial.{}.body", t.id));
                    }
                    text += t.say.as_deref().map_or(0, reading);
                    pause = text;
                }
            }
        }
        in_task += 1;
        since_save += FIXED_DT;
        if let Some(now) = s.retry_position()
            && now != saved
        {
            saved = now;
            longest = longest.max(since_save);
            since_save = 0.0;
        }

        let pos = s.player_pos();
        let pid = s.player_id();
        let me = s.base.world.players[&pid].clone();
        lowest = lowest.min(me.health / me.max_health);
        let mut input = InputFrame::default();

        if s.scene_playing() {
            input.skip_scene = pace == Pace::Skipper;
            s.step_tick(input, &mut audio);
            continue;
        }
        if let Some(page) = s.base.hud.note.clone() {
            if page.title_key != line {
                let body: u32 = page.body_keys.iter().map(|k| reading(k)).sum();
                line_left = if first {
                    body + reading(&page.title_key)
                } else {
                    12
                };
                line = page.title_key;
            }
            line_left = line_left.saturating_sub(1);
            input.interact = line_left == 0;
            s.step_tick(input, &mut audio);
            continue;
        }
        if s.active_dialogue.is_some() {
            let shown = s.active_text_key.clone().unwrap_or_default();
            if shown != line {
                line_left = if first {
                    let options: u32 = s.active_option_keys.iter().map(|k| reading(k)).sum();
                    reading(&shown) + options / 2
                } else {
                    12
                };
                // Somebody who repeats themselves ends the small talk.
                chatted_out |= shown.ends_with(".again");
                line = shown;
            }
            line_left = line_left.saturating_sub(1);
            if line_left == 0 {
                let story = line.contains("tailor") || line.contains("medic");
                let last = s.active_option_keys.len().max(1) as u8;
                input.dialogue_choice = Some(if first || story { 1 } else { last });
                line.clear();
            }
            s.step_tick(input, &mut audio);
            continue;
        }

        // The closest living threat.
        let monsters = s.base.world.monsters.iter();
        let near: Option<(f32, EntityId, AlertState)> = monsters
            .filter(|(id, m)| {
                let tiny = s.base.world.names[id].0.starts_with("tiny_");
                m.alive && !m.brain.dormant && !tiny
            })
            .map(|(&id, m)| {
                let at = s.base.world.transforms[&id].position;
                (flat_distance(at, pos), id, m.alert)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let drone =
            near.filter(|(_, id, _)| s.base.world.monsters[id].kind == uc_core::MonsterKind::Drone);
        let threatened = near.is_some_and(|(d, _, alert)| {
            d < 9.0 && matches!(alert, AlertState::Chasing | AlertState::Searching)
        });
        let hurry = matches!(
            task.as_str(),
            "sprint"
                | "barricade"
                | "crouch"
                | "lantern"
                | "wait"
                | "house"
                | "inside"
                | "hush"
                | "bell"
                | "bolt"
                | "slip"
                | "hatch"
                | "yard"
                | "still"
                | "again"
                | "shove"
                | "through"
                | "past"
                | "grille"
                | "ring"
                | "light"
                | "burn"
                | "chase"
                | "gate"
                | "strike"
                | "observe"
        );

        if pause > 0 && !threatened {
            pause -= 1;
            s.step_tick(input, &mut audio);
            continue;
        }
        pause = 0;
        if look_left > 0 && !threatened {
            look_left -= 1;
            input.look_delta[0] = 0.014;
            s.step_tick(input, &mut audio);
            continue;
        }
        look_left = 0;
        if first && !hurry {
            let here = spec.areas.iter().find(|a| {
                let room = matches!(
                    a.id.as_str(),
                    "kitchen_in"
                        | "flat"
                        | "hall"
                        | "upstairs"
                        | "passage"
                        | "laundry"
                        | "lane_in"
                        | "quarantine"
                );
                room && a.contains_xz(pos)
            });
            if let Some(room) = here.filter(|r| !rooms.contains(&r.id)) {
                rooms.insert(room.id.clone());
                look_left = (LOOK_AROUND_S / FIXED_DT) as u32;
            }
        }

        // Fight only what is already on top of us.
        if let Some((d, id, _)) = drone.filter(|(d, _, a)| {
            *d < 2.3
                && matches!(a, AlertState::Chasing | AlertState::Staggered)
                && step != 10
                && !careless
        }) {
            let at = s.base.world.transforms[&id].position;
            let turn = turn_to(pos, at, me.yaw);
            input.look_delta[0] = turn.clamp(-0.3, 0.3);
            input.strike = turn.abs() < 0.4 && d < 2.0 && me.strike_cooldown <= 0.0;
            let winding = s.base.world.monsters[&id].brain.attack_windup > 0.0;
            input.move_axis = [
                0.0,
                if winding {
                    -1.0
                } else if d > 1.5 {
                    1.0
                } else {
                    0.0
                },
            ];
            s.step_tick(input, &mut audio);
            meters += flat_distance(pos, s.player_pos());
            continue;
        }

        let fixture = |name: &str| {
            let f = spec.fixtures.iter().find(|f| f.name == name);
            f.map_or(pos, |f| f.position)
        };
        let has = |fact: &str| s.director.facts.has_flag(fact);
        let (_, goal) = s.guide_goal().unwrap_or_default();
        let mut goal = goal.unwrap_or(pos);
        let mut within = 0.9;
        let mut use_it = false;

        // Half of the notes, and people in need, when nothing is going on.
        let mut detour = None;
        if first && !hurry && !threatened {
            let seen = |p: Vec3| {
                flat_distance(p, pos) < 7.0
                    && (spec.floor_at(p) - pos.y).abs() < 1.0
                    && s.base
                        .nav
                        .find_path_within(pos, p, NavAgentProfile::Human, 900)
                        .is_some()
            };
            let notes = spec.inspectables.iter().step_by(2);
            detour = notes
                .filter(|i| !read.contains(&i.name) && !s.guide_seated())
                .map(|i| {
                    let side =
                        s.base
                            .nav
                            .find_path_within(pos, i.position, NavAgentProfile::Human, 900);
                    (i, side)
                })
                .find(|(i, side)| side.is_some() && seen(i.position))
                .map(|(i, _)| (i.position, Some(i.name.clone())));
        }
        let small_talk = first && !chatted_out && matches!(task.as_str(), "ask" | "terrace");
        if small_talk && detour.is_none() {
            // A few more words than the task asks for.
            let chats = [
                "cafe_student",
                "cafe_date_a",
                "cafe_queue_b",
                "cafe_off_driver",
            ];
            let next = chats.iter().find(|n| !has(&format!("met_{n}")));
            let npc = next.and_then(|w| spec.npcs.iter().find(|n| n.name == *w));
            detour = npc.map(|n| (n.position, None));
        }
        if first && !threatened && detour.is_none() {
            let baker = spec.npcs.iter().find(|n| n.name == "stuck_van");
            if task == "yard" && !has("got_supplies") {
                detour = Some((fixture("supplies"), None));
            } else if task == "wait" && !has("helped_van") {
                detour = Some(if !has("met_stuck_van") {
                    (baker.map_or(pos, |b| b.position), None)
                } else if !has("item_prybar") {
                    (fixture("prybar"), None)
                } else {
                    (fixture("free_van"), None)
                });
            } else if task == "upstairs" && !has("met_stuck_boy") && has("met_flat_neighbour") {
                let boy = spec.npcs.iter().find(|n| n.name == "stuck_boy");
                detour = boy.map(|b| (b.position, None));
            } else if task == "upstairs" && has("met_stuck_boy") && !has("helped_boy") {
                let next = if has("item_toy") { "give_toy" } else { "toy" };
                detour = Some((fixture(next), None));
            } else if matches!(task.as_str(), "upstairs" | "home") && !has("had_item_bandage") {
                detour = Some((fixture("bandage"), None));
            } else if task == "breath" && has("item_bandage") && !has("helped_driver") {
                let guard = spec.npcs.iter().find(|n| n.name == "stuck_driver");
                detour = Some(match guard.filter(|_| !has("met_stuck_driver")) {
                    Some(guard) => (guard.position, None),
                    None => (fixture("free_driver"), None),
                });
            }
        }

        let centre = |area: &str| {
            let a = spec.areas.iter().find(|a| a.id == area);
            a.map_or(pos, |a| (a.bounds_min + a.bounds_max) * 0.5)
        };
        let done = s.current_task().map(|t| t.done.clone());
        let trap = s.base.world.oil_pools.keys().next().copied();
        let trap = trap.map(|id| {
            (
                s.base.world.transforms[&id].position,
                s.base.world.oil_pools[&id],
            )
        });
        let mut still = false;
        match task.as_str() {
            "look" => {
                input.look_delta = [0.02, 0.0];
                still = true;
            }
            "drink" => {
                input.interact = in_task % 20 == 10;
                still = true;
            }
            "observe" => {
                input.look_delta[0] = turn_to(pos, goal, me.yaw).clamp(-0.12, 0.12);
                input.look_delta[1] = (-0.12 - me.pitch).clamp(-0.05, 0.05);
                input.observe = true;
                still = true;
                if s.guide_seated() && in_task > 400 {
                    input.move_axis = [0.0, 1.0];
                }
            }
            "strike" => {
                let turn = turn_to(pos, goal, me.yaw);
                input.look_delta[0] = turn.clamp(-0.2, 0.2);
                let d = flat_distance(goal, pos);
                input.move_axis = [0.0, if d > 1.3 { 1.0 } else { 0.0 }];
                input.strike = turn.abs() < 0.3 && d < 1.9;
                still = true;
            }
            "crouch" => {
                within = 0.5;
                input.crouch = flat_distance(goal, pos) < 1.3;
            }
            "hush" | "still" => {
                input.crouch = true;
                input.toggle_lantern = me.lantern_lit && in_task % 40 == 20;
                still = true;
            }
            "lantern" => {
                input.crouch = true;
                input.toggle_lantern = me.lantern_lit && in_task % 40 == 20;
                still = true;
            }
            "upstairs" => goal = fixture("key_four"),
            "key" => goal = fixture("key_service"),
            "fuse" => {
                let empty = ["shelf_a", "shelf_b"].into_iter().filter(|_| first);
                let next = empty.into_iter().find(|s| !has(&format!("used_{s}")));
                goal = fixture(next.unwrap_or("fuse"));
            }
            "deadlock" => goal = fixture("lane_dead"),
            "stove" | "eat" | "hatch" | "shove" | "breath" | "grille" | "cart" | "handle"
            | "captain" | "medic" | "board" | "cups_back" => within = 0.8,
            "cups" => {
                let left = (0..3).map(|i| format!("cup_{i}"));
                let next = left
                    .filter(|c| !has(&format!("used_{c}")))
                    .map(|c| fixture(&c));
                let next = next.min_by(|a, b| a.distance(pos).total_cmp(&b.distance(pos)));
                goal = next.unwrap_or(pos);
            }
            "ask" => {
                let asked = ["cafe_aunt", "cafe_date_b", "cafe_chess_b"];
                let who = asked.iter().find(|n| !has(&format!("met_{n}")));
                let npc = who.and_then(|w| spec.npcs.iter().find(|n| n.name == **w));
                goal = npc.map_or(pos, |n| n.position);
            }
            "house" => {
                let knows = has("saw_house_locked");
                goal = fixture(match (has("item_key_house"), knows) {
                    (true, _) => "house_lock",
                    (false, true) => "peg_bag",
                    (false, false) => "house_locked",
                });
            }
            "dark" => goal = fixture("panel_empty"),
            "spare" => goal = fixture("fuse_house"),
            "washers" => {
                goal = fixture(if has("washer_0") {
                    "washer_1"
                } else {
                    "washer_0"
                })
            }
            "camp" => {
                let boy = spec.npcs.iter().find(|n| n.name == "helped_boy");
                let boy = boy.filter(|_| first && has("helped_boy"));
                goal = boy.map_or(goal, |n| n.position);
            }
            "panel" => {
                // A newcomer tries the first switch before reading the rules again.
                let guess = first && !has("tried_stairs");
                goal = fixture(if guess { "panel_1" } else { "panel_3" });
                within = 0.35;
            }
            "parts" => {
                let (a, b) = if first {
                    ("rope", "oil_can")
                } else {
                    ("oil_can", "cloth")
                };
                let got = has(&format!("used_{a}"));
                goal = fixture(if got { b } else { a });
            }
            "pour" => {
                let (a, b) = (fixture("trap_south"), fixture("trap_north"));
                goal = if a.distance(pos) < b.distance(pos) {
                    a
                } else {
                    b
                };
            }
            "bell" => {
                let turn = turn_to(pos, goal, me.yaw);
                input.look_delta = [turn.clamp(-0.2, 0.2), (0.1 - me.pitch).clamp(-0.1, 0.1)];
                input.crouch = true;
                input.throw_bell = turn.abs() < 0.1 && in_task % 60 == 30;
                still = true;
            }
            "ring" | "light" | "burn" => {
                let at = trap.map_or(pos, |t| t.0);
                let stand = at - Vec3::Z * 7.0;
                if flat_distance(stand, pos) > 1.2 && in_task < 400 {
                    goal = stand;
                } else {
                    still = true;
                    let turn = turn_to(pos, at, me.yaw);
                    input.look_delta = [turn.clamp(-0.2, 0.2), (0.05 - me.pitch).clamp(-0.1, 0.1)];
                    input.throw_bell = task == "ring" && turn.abs() < 0.1 && in_task % 80 == 40;
                    let inside = trap.is_some_and(|(p, pool)| {
                        let living = s.base.world.monsters.iter().filter(|(_, m)| m.alive);
                        living
                            .filter(|(id, _)| {
                                let m = s.base.world.transforms[id].position;
                                flat_distance(m, p) < pool.radius && m.y > -5.0
                            })
                            .count()
                            >= 2
                    });
                    input.interact = task == "light" && (inside || in_task > 480);
                }
            }
            _ => match &done {
                Some(TaskDone::Reach(area)) => {
                    // Far rooms may still be shut; the near edge of an open place is enough.
                    goal = centre(area);
                    if area == "tram_past" {
                        goal = Vec3::new(-55.6, 0.0, -40.0);
                    }
                    within = 0.3;
                }
                Some(_) => {}
                // After the last step: the captain, the medic, the Threshold.
                None => {
                    let who = ["tailor_captain_arrival", "quarantine_medic_exam"];
                    let npcs = &s.base.world.npcs;
                    let next = who.iter().find_map(|w| {
                        let (id, _) = npcs
                            .iter()
                            .find(|(_, n)| n.dialogue_id == *w && !n.talked)?;
                        Some(s.base.world.transforms[id].position)
                    });
                    goal = next
                        .or_else(|| s.goal_position())
                        .unwrap_or(pos)
                        .with_y(0.0);
                    within = 1.4;
                }
            },
        }
        if careless {
            let stairs = spec.markers("stairs_door").next().unwrap_or(pos);
            match task.as_str() {
                "crouch" | "lantern" => (goal, still) = (stairs, false),
                "bell" => (goal, still) = (fixture("lane_open"), false),
                _ => {}
            }
        }
        let mut reading_note = None;
        let detour_at = detour.as_ref().map(|d| d.0);
        if let Some((at, note)) = detour.filter(|_| !s.guide_seated()) {
            goal = at;
            within = 0.9;
            still = false;
            reading_note = note;
            (input.crouch, input.observe) = (false, false);
        }
        if !still {
            let d = flat_distance(goal, pos);
            let reaches = matches!(done, Some(TaskDone::Reach(_))) && detour_at.is_none();
            use_it = !reaches;
            if d > within {
                walker.go(&s, goal, &mut input);
            } else {
                input.look_delta[0] = turn_to(pos, goal, me.yaw).clamp(-0.2, 0.2);
            }
            let runs = match pace {
                Pace::FirstTime => {
                    hurry && !matches!(task.as_str(), "wait" | "crouch" | "bolt" | "house")
                }
                _ => !matches!(task.as_str(), "wait" | "crouch" | "bolt" | "house"),
            };
            let runs = runs && !careless;
            input.sprint = runs && me.stamina > if me.sprinting { 6.0 } else { 35.0 };
            if matches!(task.as_str(), "wait" | "house") {
                // Low and slow while somebody could see; upright once the way is clear.
                input.crouch = near.is_some_and(|(d, _, _)| d < 8.0) && !threatened;
                input.sprint = threatened;
            }
        }
        if careless {
            (input.crouch, input.toggle_lantern) = (false, false);
            (input.sprint, input.throw_bell) = (false, false);
        }
        // Press E only when the prompt on screen offers what we came for.
        let shown = s.base.hud.context_prompt_key.as_deref();
        let mut things = spec
            .fixtures
            .iter()
            .filter(|f| f.position == goal)
            .peekable();
        let offered = if reading_note.is_some() {
            shown == Some("prompt.inspect") && flat_distance(goal, pos) < 1.0
        } else {
            let person = matches!(shown, Some("prompt.talk_npc" | "prompt.enter_quarantine"));
            (things.peek().is_none() && person) || things.any(|f| shown == Some(f.prompt.as_str()))
        };
        if use_it && offered && flat_distance(goal, pos) < 2.6 && in_task % 12 == 6 {
            let before = s.base.hud.toast_seq;
            input.interact = true;
            s.step_tick(input, &mut audio);
            if s.base.hud.toast_seq != before
                && let Some(key) = s.base.hud.last_toast_key.clone().filter(|_| first)
            {
                pause = reading(&key).min(900);
                if let Some(name) = key.strip_prefix("inspect.") {
                    read.insert(name.to_owned());
                }
            }
            if let Some(name) = reading_note.filter(|_| flat_distance(goal, pos) < 1.3) {
                read.insert(name);
            }
        } else {
            s.step_tick(input, &mut audio);
        }
        meters += flat_distance(pos, s.player_pos());
    }

    let mut run = super::bot_report(&s, spec, background, seed, attempts);
    run.ticks = ticks;
    GuidedReport {
        run,
        part_minutes: parts,
        tasks,
        longest_without_checkpoint_s: longest.max(since_save),
        notes_read: read.len(),
        lowest_health: lowest,
        deaths,
        meters,
    }
}
