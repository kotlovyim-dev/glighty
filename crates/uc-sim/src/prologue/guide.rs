//! The guided opening: plays the steps of `WorldSpec::story` one after another. Scenes with a
//! moving camera, tasks with a tutorial card, things to use, slow time, and checkpoints.

use uc_ai::{send_dormant, wake_monster};
use uc_audio::AudioSink;
use uc_core::{
    AlertState, AudioCue, EntityId, FIXED_DT, GameOutcome, ItemKind, MusicSlot, MusicState,
    PrologueBeat, Quat, Vec3,
    VisualEventKind,
};
use uc_ecs::{InputFrame, NameTag, OilPool, PrimitiveMesh, SurfaceStyle, Transform3D};
use uc_physics::PhysicsBackend;
use uc_ui::TutorialCard;
use uc_world::{FixtureSpec, GoalPoint, SceneShot, StoryTask, TaskDone};

use super::{CinematicShot, PrologueSession, hold_presses};
use crate::flat_distance;
use crate::life::SHELTER_Y;

/// Hold the skip key this long to end a scene.
const SKIP_HOLD_S: f32 = 0.6;
const LETTERBOX_S: f32 = 0.45;
const NIGHTFALL_S: f32 = 6.0;
const SLOW_RATE: f32 = 0.3;
/// Real seconds slow time lasts when the player does nothing.
const SLOW_MAX_S: f32 = 4.0;
const CARD_DONE_S: f32 = 0.8;
/// Holding a direction this long gets the player out of the chair.
const STAND_UP_S: f32 = 0.25;
const HINTS_AT_S: [f32; 2] = [45.0, 90.0];
const MATCH_REACH_M: f32 = 14.0;
const HELPED_LEAVES_M: f32 = 9.0;
const DOOR_BANG_EVERY_S: f32 = 2.6;
/// The Stalker needs this long to get round the tram.
const WAY_ROUND_S: f32 = 5.0;
/// The hatch: first grab, pause between grabs, how far the claw reaches, and what it costs.
const HATCH_FIRST_S: f32 = 5.0;
/// Pause between two shoves at something heavy.
const HEAVE_S: f32 = 0.55;
const CLAW_EVERY_S: f32 = 3.0;
const CLAW_REACH_M: f32 = 2.0;
const CLAW_DAMAGE: f32 = 12.0;
/// After the back door opens the barricade lasts this long.
const BARRICADE_HOLDS_S: f32 = 20.0;
const CHASE_FROM_M: f32 = 7.0;
const WINDOW_VIEW_M: f32 = 9.0;
const WINDOW_DAMAGE: f32 = 45.0;
const THANKS_AFTER_S: f32 = 0.9;
/// The street goes quiet this long before the Rift opens.
const HUSH_S: f32 = 2.0;
/// Sounds fade with distance; what the whole street must hear is this much louder.
pub(super) const FAR_SOUND: f32 = 7.0;

#[derive(Clone, Copy, Debug, Default)]
struct ScenePlay {
    shot: usize,
    time: f32,
}

/// A monster that follows the script instead of its senses.
#[derive(Clone, Debug)]
struct Actor {
    id: EntityId,
    path: Vec<Vec3>,
    speed: f32,
    /// Stays under the script this long after it arrives. Negative: until told otherwise.
    hold: f32,
}

/// Where a retry begins.
#[derive(Clone, Debug)]
struct Retry {
    step: usize,
    task: usize,
    facts: uc_narrative::PrologueDirector,
    talked: Vec<String>,
    bells: u32,
    notebook: uc_ai::MonsterNotebook,
    loot: uc_loot::LootInventory,
    /// How long the Rift had been growing, in seconds.
    rift_age: f32,
    place: Option<Vec3>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Guide {
    pub(super) active: bool,
    step: usize,
    task: usize,
    /// The task's opening effects have run.
    begun: bool,
    scene: Option<ScenePlay>,
    /// Set once the scene of this step is over.
    scene_over: bool,
    skip: f32,
    letterbox: f32,
    say: Option<(String, f32)>,
    card: Option<TutorialCard>,
    card_done: f32,
    /// The next card waits until the finished one has shown its check mark.
    next_card: Option<TutorialCard>,
    /// Somebody about to say thank you, and when.
    thanks: Option<(Vec3, f32)>,
    /// How many hints of this task have been given.
    hints: usize,
    /// Seconds spent on this task, and progress of its own kind (turning, hiding).
    spent: f32,
    amount: f32,
    slow_left: f32,
    slow_part: f32,
    daylight: f32,
    dark: bool,
    seated: bool,
    rising: f32,
    bang: f32,
    /// How often something outside has seen the player during this task.
    glimpses: u32,
    /// Shoves given to something heavy, and the time until the next one.
    heaves: u32,
    heave_rest: f32,
    actors: Vec<Actor>,
    pack: Vec<EntityId>,
    tiny: Option<EntityId>,
    stalker: Option<EntityId>,
    retry: Option<Retry>,
}

impl Guide {
    pub(super) fn hash_into(&self, mut mix: impl FnMut(u64)) {
        if !self.active {
            return;
        }
        mix((self.step as u64) << 32 | (self.task as u64) << 8 | u64::from(self.begun));
        mix(self.scene.map_or(u64::MAX, |s| {
            (s.shot as u64) << 32 | u64::from(s.time.to_bits())
        }));
        for pair in [
            [self.skip, self.spent],
            [self.amount, self.slow_left],
            [self.slow_part, self.rising],
            [self.bang, self.daylight],
        ] {
            mix(u64::from(pair[0].to_bits()) << 32 | u64::from(pair[1].to_bits()));
        }
        mix(u64::from(self.glimpses) << 32 | u64::from(self.heaves));
        mix(u64::from(self.heave_rest.to_bits()));
        mix(u64::from(self.dark) | u64::from(self.seated) << 1 | u64::from(self.scene_over) << 2);
        for actor in &self.actors {
            mix(u64::from(actor.id.index) << 32 | u64::from(actor.hold.to_bits()));
            mix(actor.path.len() as u64);
        }
        if let Some(r) = &self.retry {
            mix(r.facts.state_hash() ^ r.notebook.state_hash());
            mix((r.step as u64) << 32 | (r.task as u64) << 8 | u64::from(r.bells));
        }
    }
}

/// A smooth curve through the key points. `t` runs from 0 to 1 over all of them.
fn along(points: &[Vec3], t: f32) -> Vec3 {
    let last = points.len().saturating_sub(1);
    if last == 0 {
        return points.first().copied().unwrap_or_default();
    }
    let at = t.clamp(0.0, 1.0) * last as f32;
    let i = (at as usize).min(last - 1);
    let f = at - i as f32;
    let (a, b) = (points[i], points[i + 1]);
    let before = points[i.saturating_sub(1)];
    let after = points[(i + 2).min(last)];
    let (ta, tb) = ((b - before) * 0.5, (after - a) * 0.5);
    let (f2, f3) = (f * f, f * f * f);
    a * (2.0 * f3 - 3.0 * f2 + 1.0)
        + ta * (f3 - 2.0 * f2 + f)
        + b * (3.0 * f2 - 2.0 * f3)
        + tb * (f3 - f2)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Facts that are true once a task is done.
fn facts_of(done: &TaskDone) -> Vec<String> {
    match done {
        TaskDone::Facts(all) => all.clone(),
        TaskDone::Count(n, some) => some.iter().take(*n as usize).cloned().collect(),
        _ => Vec::new(),
    }
}

impl PrologueSession {
    pub(super) fn start_guide(&mut self) {
        let named = |start: &str| -> Vec<EntityId> {
            let names = &self.base.world.names;
            let monsters = self.base.world.monsters.keys();
            monsters
                .filter(|id| names.get(id).is_some_and(|n| n.0.starts_with(start)))
                .copied()
                .collect()
        };
        self.guide = Guide {
            active: !self.base.spec.story.is_empty(),
            pack: named("pack_"),
            tiny: named("tiny_").first().copied(),
            stalker: self.monster(uc_core::MonsterKind::Stalker),
            daylight: 1.0,
            seated: true,
            ..Default::default()
        };
        self.power = (self.base.spec.power.iter())
            .map(|p| (p.name.clone(), p.on))
            .collect();
        if !self.guide.active {
            self.guide.daylight = 0.0;
            self.guide.seated = false;
            return;
        }
        let pid = self.player_id();
        let friend = self.entity("cafe_friend");
        let friend = friend.map(|id| self.base.world.transforms[&id].position);
        let at = self.player_pos();
        let rift = self.rift_anchor();
        let player = self.base.world.players.get_mut(&pid).unwrap();
        player.lantern_lit = false;
        player.activity = uc_core::Activity::Sit;
        let look = friend.map_or(rift, |f| f.lerp(rift, 0.2));
        player.yaw = (at.x - look.x).atan2(at.z - look.z);
        // Things that can be shoved stand in the way until they are.
        let boxes: Vec<(String, Vec3)> = (self.base.spec.fixtures.iter())
            .filter_map(|f| f.moves.as_ref())
            .filter_map(|(name, _)| {
                let b = self.base.spec.static_boxes.iter().find(|b| b.name == *name)?;
                Some((name.clone(), b.center))
            })
            .collect();
        for (name, center) in boxes {
            self.put_box(&name, center);
        }
        for line in self.power.clone().into_keys() {
            self.show_power(&line);
        }
        self.show_helped(true);
    }

    fn entity(&self, name: &str) -> Option<EntityId> {
        let names = &self.base.world.names;
        names.iter().find_map(|(&id, n)| (n.0 == name).then_some(id))
    }

    fn put_box(&mut self, name: &str, center: Vec3) {
        let Some(half) = (self.base.spec.static_boxes.iter())
            .find(|b| b.name == name)
            .map(|b| b.half_extents)
        else {
            return;
        };
        self.base.physics.add_removable_box(name, center, half);
        let (min, max) = (center - half, center + half);
        if min.y - self.base.spec.floor_at(center) < crate::DOORWAY_M {
            self.base.nav.add_obstacle_aabb(name, min, max, false);
        } else {
            // Lifted out of the way: people walk under it.
            self.base.nav.remove_obstacle(name);
        }
        self.base.nav.process_dirty_tiles(usize::MAX);
        self.base.physics.refresh_queries();
        if let Some(id) = self.entity(name) {
            self.base.world.transforms.get_mut(&id).unwrap().position = center;
        }
    }

    fn fact(&self, key: &str) -> bool {
        match key.strip_prefix('!') {
            Some(key) => !self.director.facts.has_flag(key),
            None => self.director.facts.has_flag(key),
        }
    }

    fn set_fact(&mut self, key: &str, on: bool) {
        self.director.facts.set_bool(key, on);
        if on && key.starts_with("item_") {
            self.director.facts.set_bool(&format!("had_{key}"), true);
        }
    }

    /// What the player carries: `item_fuse`, `item_key_service` and so on.
    pub fn items(&self) -> Vec<String> {
        let given = self.base.spec.fixtures.iter().flat_map(|f| &f.gives);
        given
            .filter(|g| g.starts_with("item_") && self.fact(g))
            .cloned()
            .collect()
    }

    /// Whether a power line of the level has current, such as `laundry`.
    pub fn power_on(&self, line: &str) -> bool {
        self.power.get(line).copied().unwrap_or(false)
    }

    /// Number of the step being played, 0 to 12, and the id of its current task.
    pub fn story_position(&self) -> Option<(usize, &str)> {
        let task = self.current_task().map_or("", |t| t.id.as_str());
        self.guide.active.then_some((self.guide.step, task))
    }

    pub fn current_task(&self) -> Option<&StoryTask> {
        let g = &self.guide;
        if !g.active || g.scene.is_some() {
            return None;
        }
        self.base.spec.story.get(g.step)?.tasks.get(g.task)
    }

    /// Whether the hero still sits at the table.
    pub fn guide_seated(&self) -> bool {
        self.guide.seated
    }

    /// Step and task a retry would begin with.
    pub fn retry_position(&self) -> Option<(usize, String)> {
        let r = self.guide.retry.as_ref()?;
        let task = self.base.spec.story[r.step].tasks.get(r.task);
        Some((r.step, task.map_or(String::new(), |t| t.id.clone())))
    }

    pub fn scene_playing(&self) -> bool {
        self.guide.scene.is_some()
    }

    /// Part of the next simulated tick that has already gone by in slow time, `0..1`.
    /// The picture can blend between the last two ticks with it.
    pub fn tick_fraction(&self) -> f32 {
        self.guide.slow_part
    }

    fn shot(&self) -> Option<(&SceneShot, f32)> {
        let play = self.guide.scene?;
        let shot = self.base.spec.story.get(self.guide.step)?.scene.get(play.shot)?;
        Some((shot, play.time))
    }

    pub(super) fn scene_camera(&self) -> Option<CinematicShot> {
        let (shot, time) = self.shot()?;
        let t = smooth((time / shot.seconds).clamp(0.0, 1.0));
        Some(CinematicShot {
            eye: along(&shot.eye, t),
            target: along(&shot.target, t),
            fov_y_deg: shot.fov.0 + (shot.fov.1 - shot.fov.0) * t,
            shot: (self.guide.step * 100 + self.guide.scene?.shot + 1) as u32,
        })
    }

    /// The usable fixture within reach: `(distance, index, ready)`.
    pub(super) fn fixture_in_reach(&self, pos: Vec3) -> Option<(f32, usize, bool)> {
        let list = self.base.spec.fixtures.iter().enumerate();
        list.filter(|(_, f)| f.repeat || !self.fact(&f.used_fact()))
            .filter(|(_, f)| f.when.iter().all(|w| self.fact(w)))
            .map(|(i, f)| (flat_distance(f.position, pos), i, f))
            .filter(|(d, _, f)| *d <= f.radius)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(d, i, f)| (d, i, f.needs.iter().all(|n| self.fact(n))))
    }

    /// The pool of a trap that waits for a match, when the player is at a good distance.
    /// `Err` means the player is standing in the oil.
    fn pool_to_light(&self) -> Option<Result<EntityId, ()>> {
        let pos = self.player_pos();
        if !self.guide.active {
            return None;
        }
        let world = &self.base.world;
        world.oil_pools.iter().find_map(|(&id, pool)| {
            let d = flat_distance(world.transforms[&id].position, pos);
            let waiting = !pool.ignited && !pool.spent() && d <= MATCH_REACH_M;
            waiting.then_some(if d > pool.radius + 0.4 { Ok(id) } else { Err(()) })
        })
    }

    /// The pack is coming: E means the match, whatever else lies around.
    fn match_in_hand(&self) -> bool {
        self.guide.step == 8 && self.current_task().is_some_and(|t| t.id == "light")
    }

    /// Prompt for what E would do here, if the story has something to say about it.
    pub(super) fn guide_prompt(&self, pos: Vec3, other: f32) -> Option<String> {
        if !self.guide.active {
            return None;
        }
        let match_first = self.match_in_hand();
        if let Some((d, i, ready)) = self.fixture_in_reach(pos)
            && (ready || d < other)
            && !match_first
        {
            return Some(self.base.spec.fixtures[i].prompt.clone());
        }
        match self.pool_to_light() {
            Some(Ok(_)) => Some("prompt.light_oil".into()),
            Some(Err(())) => Some("prompt.step_back".into()),
            None => None,
        }
    }

    /// E near something of the story. `other` is the distance to a person or a note nearby.
    pub(super) fn use_fixture(&mut self, other: f32, audio: &mut impl AudioSink) -> bool {
        let pos = self.player_pos();
        let match_first = self.match_in_hand();
        if let Some((d, i, ready)) = self.fixture_in_reach(pos)
            && (ready || d < other)
            && !match_first
        {
            let fixture = self.base.spec.fixtures[i].clone();
            if fixture.name == "house_lock" && self.followed() {
                self.base.toast("toast.not_followed");
            } else if ready && self.heaved(&fixture, audio) {
                self.apply_fixture(&fixture, audio);
            } else if ready {
                // Not yet.
            } else {
                self.base.toast(&fixture.missing.unwrap_or_default());
                audio.play_3d(AudioCue::FootstepWood, fixture.position, 0.4, 0.05);
            }
            return true;
        }
        let far = other == f32::INFINITY || match_first;
        match self.pool_to_light().filter(|_| far) {
            Some(Ok(pool)) => {
                self.base.light_pool(pool, audio);
                self.set_fact("trap_lit", true);
                true
            }
            Some(Err(())) => {
                self.base.toast("prompt.step_back");
                true
            }
            None => false,
        }
    }

    /// A heavy thing needs several shoves, each of them loud. True when it gives way.
    fn heaved(&mut self, f: &FixtureSpec, audio: &mut impl AudioSink) -> bool {
        if f.heavy == 0 {
            return true;
        }
        if self.guide.heave_rest > 0.0 {
            return false;
        }
        if self.guide.heaves >= f.heavy {
            self.guide.heaves = 0;
            return true;
        }
        self.guide.heaves += 1;
        self.guide.heave_rest = HEAVE_S;
        audio.play_3d(AudioCue::DoorSlam, f.position, 0.7, 0.05);
        self.base
            .visual_event(VisualEventKind::PushHeavy, f.position, 0.5);
        false
    }

    fn apply_fixture(&mut self, f: &FixtureSpec, audio: &mut impl AudioSink) {
        self.set_fact(&f.used_fact(), true);
        for fact in &f.gives {
            self.set_fact(fact, true);
        }
        for fact in &f.spends {
            self.set_fact(fact, false);
        }
        if let Some(text) = &f.text {
            self.base.toast(text);
        }
        let cue = if f.takes.is_some() {
            AudioCue::RemnantStitch
        } else if f.moves.is_some() {
            AudioCue::CrateSmash
        } else {
            AudioCue::DialogueClick
        };
        audio.play_3d(cue, f.position, 0.6, 0.05);
        if f.takes.is_some() {
            self.base
                .visual_event(VisualEventKind::PickUp, f.position, 0.3);
        }
        if f.gives.iter().any(|g| g.starts_with("helped_")) {
            self.base
                .visual_event(VisualEventKind::HelpUp, f.position, 0.4);
        } else if f.moves.is_some() {
            self.base
                .visual_event(VisualEventKind::PushHeavy, f.position, 0.5);
        } else if f.power.is_some() || (f.opens.is_some() && !f.needs.is_empty()) {
            self.base
                .visual_event(VisualEventKind::TurnKey, f.position, 0.2);
        }
        const KIND: [&str; 3] = ["served", "pass_back", "cups_back"];
        let kind = |g: &String| g.starts_with("helped_") || KIND.contains(&g.as_str());
        if f.gives.iter().any(kind) {
            self.expect_thanks(f.position);
        }
        if f.name == "free_van" {
            self.shove_crate();
        }
        if f.name == "supplies" {
            let pid = self.player_id();
            self.base.world.players.get_mut(&pid).unwrap().bells_remaining += 2;
        }
        self.settle_fixture(f);
        if let Some(door) = &f.opens {
            self.base.unlock_door(door, audio);
        }
        if let Some(line) = &f.power {
            self.switch_power(Some(line));
        }
        if f.gives.iter().any(|g| g == "trap_set") {
            self.pour_trap(f.position);
            audio.play_3d(AudioCue::Drip, f.position, 0.9, 0.0);
        }
    }

    /// Whoever is nearest to `at` says thank you, a moment later.
    pub(super) fn expect_thanks(&mut self, at: Vec3) {
        let world = &self.base.world;
        let people = world.npcs.keys().map(|id| world.transforms[id].position);
        let near = people.filter(|p| p.y > SHELTER_Y && flat_distance(*p, at) < 3.0);
        let who = near.min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
        self.guide.thanks = who.map(|p| (p, THANKS_AFTER_S));
    }

    /// Something close by is after the player. Nobody opens a house full of people to that.
    fn followed(&self) -> bool {
        let pos = self.player_pos();
        self.living_pack().iter().any(|id| {
            let m = &self.base.world.monsters[id];
            let at = self.base.world.transforms[id].position;
            !m.brain.dormant && m.alert == AlertState::Chasing && flat_distance(at, pos) < 9.0
        })
    }

    /// The baker's crate screeches, unless there is a tool for it or something louder.
    fn shove_crate(&mut self) {
        let ringing = self.base.world.bell_decoys.values().any(|b| b.grounded);
        if ringing || self.fact("item_prybar") {
            return;
        }
        self.base.toast("toast.van_loud");
        let player = self.player_pos();
        for id in self.living_pack() {
            if !self.base.world.monsters[&id].brain.dormant {
                self.hunt(id, player);
            }
        }
    }

    /// The lasting marks a used fixture leaves on the level.
    fn settle_fixture(&mut self, f: &FixtureSpec) {
        if let Some(id) = f.takes.as_deref().and_then(|name| self.entity(name)) {
            self.base.world.transforms.get_mut(&id).unwrap().position.y = SHELTER_Y;
        }
        if let Some((name, to)) = &f.moves {
            self.put_box(name, *to);
        }
    }

    /// Gives the current to one line and takes it from the others; `None` is a blackout.
    fn switch_power(&mut self, to: Option<&str>) {
        for line in self.base.spec.power.clone() {
            let on = Some(line.name.as_str()) == to;
            self.power.insert(line.name.clone(), on);
            self.set_fact(&format!("power_{}", line.name), on);
            self.show_power(&line.name);
        }
    }

    fn show_power(&mut self, line: &str) {
        let on = self.power_on(line);
        let Some(spec) = self.base.spec.power.iter().find(|p| p.name == line) else {
            return;
        };
        for lamp in &spec.lights {
            let full = (self.base.spec.lights.iter()).find(|l| l.name == *lamp);
            let id = self.entity(lamp);
            if let Some((full, id)) = full.zip(id)
                && let Some(light) = self.base.world.lights.get_mut(&id)
            {
                light.intensity = if on { full.intensity } else { 0.0 };
            }
        }
    }

    /// Oil with a cloth burns longer, a rope holds whatever runs in, and every pair works.
    fn pour_trap(&mut self, at: Vec3) {
        let has = |k: &str| self.fact(k);
        let radius = if has("item_oil") { 2.1 } else { 1.6 };
        for item in ["item_oil", "item_cloth"] {
            self.set_fact(item, false);
        }
        let world = &mut self.base.world;
        let id = world.spawn(Transform3D::from_translation(at + Vec3::Y * 0.03));
        world.names.insert(id, NameTag("trap_oil".into()));
        world.oil_pools.insert(
            id,
            OilPool {
                radius,
                ignited: false,
                burn_remaining: 0.0,
            },
        );
        world.meshes.insert(
            id,
            PrimitiveMesh::Cylinder {
                radius,
                half_height: 0.02,
            },
        );
        world.styles.insert(
            id,
            SurfaceStyle {
                base_color: [0.12, 0.11, 0.11],
                ember_intensity: 0.12,
                material_id: 15,
            },
        );
        self.base.visual_event(VisualEventKind::Pour, at, 0.6);
    }

    /// People who were helped leave, and turn up at the checkpoint.
    fn show_helped(&mut self, at_once: bool) {
        let player = self.player_pos();
        for npc in &self.base.spec.npcs {
            let stuck = npc.name.strip_prefix("stuck_");
            let Some(who) = stuck.or(npc.name.strip_prefix("helped_")) else {
                continue;
            };
            let helped = self.fact(&format!("helped_{who}"));
            let here = helped != stuck.is_some();
            let Some(id) = self.entity(&npc.name) else {
                continue;
            };
            let at = &mut self.base.world.transforms.get_mut(&id).unwrap().position;
            let away = at_once || flat_distance(npc.position, player) > HELPED_LEAVES_M;
            if (at.y > SHELTER_Y) != here && away {
                at.y = if here { npc.position.y } else { SHELTER_Y };
            }
        }
    }

    // ---------------------------------------------------------------- monsters on a script

    fn act(&mut self, id: EntityId, from: Vec3, path: Vec<Vec3>, speed: f32, hold: f32) {
        if !self.base.world.monsters[&id].alive {
            return;
        }
        let next = path.first().copied().unwrap_or(self.player_pos());
        let yaw = (from.x - next.x).atan2(from.z - next.z);
        let from = from.with_y(self.base.spec.floor_at(from));
        wake_monster(&mut self.base.world, id, from, yaw);
        self.guide.actors.retain(|a| a.id != id);
        self.guide.actors.push(Actor {
            id,
            path,
            speed,
            hold,
        });
    }

    fn living_pack(&self) -> Vec<EntityId> {
        let alive = |id: &&EntityId| self.base.world.monsters[id].alive;
        self.guide.pack.iter().filter(alive).copied().collect()
    }

    fn dismiss(&mut self, id: EntityId) {
        self.guide.actors.retain(|a| a.id != id);
        if self.base.world.monsters[&id].alive {
            send_dormant(&mut self.base.world, id);
        }
    }

    fn dismiss_pack(&mut self) {
        for id in self.living_pack() {
            self.dismiss(id);
        }
    }

    /// Puts a monster into the level with a beat to walk. From here on it uses its own senses.
    fn post(&mut self, id: EntityId, at: Vec3, beat: Vec<Vec3>) {
        self.guide.actors.retain(|a| a.id != id);
        let to = beat.first().copied().unwrap_or(at + Vec3::Z);
        let yaw = (at.x - to.x).atan2(at.z - to.z);
        let at = at.with_y(self.base.spec.floor_at(at));
        wake_monster(&mut self.base.world, id, at, yaw);
        let m = self.base.world.monsters.get_mut(&id).unwrap();
        m.patrol_points = beat;
        m.patrol_index = 0;
        m.alert = AlertState::Calm;
        m.suspicion = 0.0;
        m.last_known_pos = None;
    }

    /// Sends a monster after somebody or something at `to`.
    fn hunt(&mut self, id: EntityId, to: Vec3) {
        if let Some(m) = self.base.world.monsters.get_mut(&id) {
            m.alert = AlertState::Chasing;
            m.suspicion = uc_ai::NOTICE_SPOTTED;
            m.last_known_pos = Some(to);
            m.search_timer = uc_ai::SEARCH_DURATION_S;
            m.brain.reaction = 0.0;
        }
    }

    /// Whether a monster is in play and in the laundry room.
    fn player_room_has(&self, id: EntityId) -> bool {
        let at = self.base.world.transforms[&id].position;
        self.base.spec.in_area("laundry", at) && !self.base.world.monsters[&id].brain.dormant
    }

    fn step_actors(&mut self) {
        let mut actors = std::mem::take(&mut self.guide.actors);
        actors.retain_mut(|a| {
            let world = &mut self.base.world;
            let Some(m) = world.monsters.get_mut(&a.id).filter(|m| m.alive) else {
                return false;
            };
            if m.stagger_timer > 0.0 {
                return true;
            }
            m.alert = AlertState::Calm;
            m.suspicion = 0.0;
            m.last_known_pos = None;
            m.brain.reaction = 0.1;
            m.brain.attack_windup = 0.0;
            let tf = world.transforms.get_mut(&a.id).unwrap();
            let mut velocity = Vec3::ZERO;
            if let Some(&next) = a.path.first() {
                let to = (next - tf.position).with_y(0.0);
                let reach = a.speed * FIXED_DT;
                let step = to.clamp_length_max(reach);
                velocity = step / FIXED_DT;
                tf.position += step;
                tf.position.y = self.base.spec.floor_at(tf.position);
                let yaw = (-to.x).atan2(-to.z);
                if to.length() > 0.05 {
                    let turned = (tf.rotation).slerp(Quat::from_rotation_y(yaw), 0.15);
                    tf.rotation = turned.normalize();
                    m.facing_yaw = yaw;
                }
                if to.length() <= reach + 0.02 {
                    a.path.remove(0);
                }
            } else if a.hold >= 0.0 {
                a.hold -= FIXED_DT;
            }
            if let Some(v) = world.velocities.get_mut(&a.id) {
                v.0 = velocity;
            }
            let over = a.path.is_empty() && (-0.5..=0.0).contains(&a.hold) && a.hold != -0.5;
            if over {
                world.monsters.get_mut(&a.id).unwrap().brain.reaction = 0.0;
            }
            !over
        });
        actors.append(&mut self.guide.actors);
        self.guide.actors = actors;
    }

    // ---------------------------------------------------------------- steps and tasks

    /// Runs before the world moves. Returns `None` when this tick is swallowed by slow time.
    pub(super) fn guide_input(&mut self, mut input: InputFrame) -> Option<InputFrame> {
        if !self.guide.active {
            return Some(input);
        }
        if self.guide.scene.is_some() {
            let held = if input.skip_scene { self.guide.skip + FIXED_DT } else { 0.0 };
            self.guide.skip = held;
            return Some(InputFrame::default());
        }
        self.guide.skip = 0.0;
        if self.guide.slow_left > 0.0 {
            let acted = input.move_axis != [0.0, 0.0]
                || input.crouch
                || input.interact
                || input.throw_bell
                || input.toggle_lantern
                || input.strike;
            self.guide.slow_left -= FIXED_DT;
            // The card has to be seen before a held key can end it.
            let seen = self.guide.slow_left < SLOW_MAX_S - 0.7;
            if acted && seen {
                self.guide.slow_left = 0.0;
            }
            self.guide.slow_part += SLOW_RATE;
            if self.guide.slow_left > 0.0 && self.guide.slow_part < 1.0 {
                let pid = self.player_id();
                let player = self.base.world.players.get_mut(&pid).unwrap();
                player.yaw += input.look_delta[0];
                player.pitch = (player.pitch + input.look_delta[1]).clamp(-1.1, 0.9);
                input.look_delta = [0.0; 2];
                hold_presses(&mut self.held_input, &input);
                return None;
            }
            self.guide.slow_part = (self.guide.slow_part - 1.0).max(0.0);
            if self.guide.slow_left <= 0.0 {
                self.guide.slow_part = 0.0;
            }
        }
        if self.guide.seated {
            let wants_up = input.move_axis != [0.0, 0.0];
            if self.guide.step >= 2 && wants_up {
                self.guide.rising += FIXED_DT;
                if self.guide.rising >= STAND_UP_S {
                    self.stand_up();
                }
            }
            if self.guide.seated {
                input.move_axis = [0.0; 2];
                input.sprint = false;
                input.crouch = false;
                input.strike = false;
                input.throw_bell = false;
            }
        }
        // Nobody rings bells or swings a broom at the guests.
        if self.guide.step < 4 {
            input.throw_bell = false;
            input.strike &= self.guide.step == 2;
        }
        Some(input)
    }

    fn stand_up(&mut self) {
        self.guide.seated = false;
        let pid = self.player_id();
        let player = self.base.world.players.get_mut(&pid).unwrap();
        player.activity = uc_core::Activity::Free;
    }

    pub(super) fn guide_step(&mut self, input: &InputFrame, audio: &mut impl AudioSink) {
        if !self.guide.active || self.base.outcome != GameOutcome::Playing {
            return;
        }
        self.step_actors();
        if let Some((at, left)) = &mut self.guide.thanks {
            *left -= FIXED_DT;
            if *left <= 0.0 {
                let at = *at;
                self.guide.thanks = None;
                self.base.visual_event(VisualEventKind::Thank, at, 0.2);
            }
        }
        if self.base.tick.is_multiple_of(20) {
            self.show_helped(false);
        }
        if self.guide.dark {
            self.guide.daylight = (self.guide.daylight - FIXED_DT / NIGHTFALL_S).max(0.0);
        }
        let bars = if self.guide.scene.is_some() { 1.0 } else { 0.0 };
        let slide = FIXED_DT / LETTERBOX_S;
        self.guide.letterbox += (bars - self.guide.letterbox).clamp(-slide, slide);
        if let Some((_, left)) = &mut self.guide.say {
            *left -= FIXED_DT;
            if *left <= 0.0 {
                self.guide.say = None;
            }
        }
        if self.guide.card_done > 0.0 {
            self.guide.card_done -= FIXED_DT;
            if self.guide.card_done <= 0.0 {
                self.guide.card = self.guide.next_card.take();
            }
        }
        if self.guide.scene.is_some() {
            self.step_scene(audio);
            return;
        }
        let Some(step) = self.base.spec.story.get(self.guide.step).cloned() else {
            return;
        };
        if !self.guide.scene_over {
            if self.guide.task == 0 && !step.scene.is_empty() {
                self.guide.scene = Some(ScenePlay::default());
                self.guide.skip = 0.0;
                self.close_dialogue();
                self.scene_cue(0, audio);
                return;
            }
            self.guide.scene_over = true;
        }
        let left = (step.leave.as_ref()).is_some_and(|area| self.player_in(area));
        let Some(task) = step.tasks.get(self.guide.task).filter(|_| !left) else {
            self.guide.step += 1;
            self.guide.task = 0;
            self.guide.begun = false;
            self.guide.scene_over = false;
            return;
        };
        if !self.guide.begun {
            self.begin_task(task, step.place.as_deref(), audio);
        }
        self.run_task(task, audio);
        let talking = self.active_dialogue.is_some() || self.reading.is_some();
        if !talking {
            self.guide.spent += FIXED_DT;
        }
        self.guide.heave_rest = (self.guide.heave_rest - FIXED_DT).max(0.0);
        let progress = self.task_progress(task, input);
        let due = HINTS_AT_S.iter().filter(|at| self.guide.spent >= **at);
        self.guide.hints = due.count().min(task.hints.len());
        if let Some(card) = (self.guide.card.as_mut()).filter(|_| self.guide.card_done <= 0.0) {
            card.progress = progress.min(0.99);
        }
        if progress >= 1.0 && !talking {
            self.guide.next_card = None;
            if let Some(card) = &mut self.guide.card
                && self.guide.card_done <= 0.0
            {
                card.progress = 1.0;
                self.guide.card_done = CARD_DONE_S;
            }
            self.guide.task += 1;
            self.guide.begun = false;
            self.guide.slow_left = 0.0;
            self.guide.slow_part = 0.0;
        }
    }

    fn speak(&mut self, key: String) {
        self.guide.say = Some((key, 5.0));
    }

    fn step_scene(&mut self, audio: &mut impl AudioSink) {
        let Some(mut play) = self.guide.scene else {
            return;
        };
        let shots = self.base.spec.story[self.guide.step].scene.len();
        play.time += FIXED_DT;
        let skipped = self.guide.skip >= SKIP_HOLD_S;
        if skipped {
            // Everything that happens in the scene still happens.
            for shot in play.shot + 1..shots {
                self.scene_cue(shot, audio);
            }
            play.shot = shots;
        } else if self.shot().is_some_and(|(s, _)| play.time >= s.seconds) {
            play = ScenePlay {
                shot: play.shot + 1,
                time: 0.0,
            };
            if play.shot < shots {
                self.scene_cue(play.shot, audio);
            }
        }
        if play.shot < shots {
            self.guide.scene = Some(play);
            return;
        }
        self.guide.scene = None;
        self.guide.scene_over = true;
        self.guide.skip = 0.0;
        // Whoever was still on the way in the scene has arrived.
        for a in &mut self.guide.actors {
            if let Some(&end) = a.path.last() {
                self.base.world.transforms.get_mut(&a.id).unwrap().position =
                    end.with_y(self.base.spec.floor_at(end));
                a.path.clear();
            }
        }
    }

    /// What happens at the start of a shot.
    fn scene_cue(&mut self, shot: usize, audio: &mut impl AudioSink) {
        let id = self.base.spec.story[self.guide.step].id.clone();
        let markers = |s: &Self, m: &str| s.base.spec.markers(m).collect::<Vec<_>>();
        match (id.as_str(), shot) {
            ("rift", 1) => {
                self.director.advance_to(PrologueBeat::RiftOpens);
                self.sound_siren(audio);
                self.tear_open(audio);
                self.drone_out = true;
                self.guide.dark = true;
                self.stand_up();
            }
            ("rift", 2) => {
                let rift = self.rift_anchor();
                let out = markers(self, "pack_out");
                for (i, id) in self.living_pack().into_iter().enumerate() {
                    let to = out[i % out.len()];
                    let from = rift + (to - rift).normalize_or_zero() * (0.3 * (i % 3) as f32);
                    self.act(id, from, vec![to], 2.6 + 0.35 * (i % 4) as f32, -1.0);
                }
                audio.play_3d(AudioCue::MonsterGrowl, rift, FAR_SOUND, 0.05);
            }
            ("rift", 3) => {
                let (rift, to) = (self.rift_anchor(), self.marker("stalker_out"));
                if let Some(id) = self.guide.stalker {
                    self.act(id, rift, vec![to], 1.5, -1.0);
                }
                audio.play_3d(AudioCue::MonsterGrowl, rift, FAR_SOUND, 0.0);
                self.base.impact(0.5);
            }
            ("strong", 0) => {
                let (from, turn) = (self.marker("strong_from"), self.marker("strong_turn"));
                let pool = self.entity("trap_oil");
                let fire = pool.map_or(Vec3::new(turn.x, 0.0, 6.0), |id| {
                    self.base.world.transforms[&id].position
                });
                self.dismiss_pack();
                let stop = Vec3::new(turn.x, 0.0, fire.z - 2.6);
                if let Some(id) = self.guide.stalker {
                    self.act(id, from, vec![turn, stop], 3.2, 0.8);
                }
                self.base.smash_door("door_lane", audio);
                // The camera looks back while the hero is already running.
                let ahead = self.marker("step_chase");
                let pid = self.player_id();
                let player = self.player_pos();
                if player.z > stop.z - 5.0 || player.x < ahead.x - 3.0 {
                    self.base.world.transforms.get_mut(&pid).unwrap().position = ahead;
                }
                self.base.world.players.get_mut(&pid).unwrap().yaw = 0.0;
            }
            ("strong", 1) => {
                let at = self.marker("strong_turn");
                audio.play_3d(AudioCue::MonsterGrowl, at, 1.0, 0.0);
                self.base.impact(0.6);
            }
            ("tailors", 0) => {
                let out = markers(self, "tailor_out");
                for (npc, at) in ["tailor_captain_01", "tailor_heavy_01", "tailor_needle"]
                    .iter()
                    .zip(out)
                {
                    if let Some(id) = self.entity(npc) {
                        let tf = self.base.world.transforms.get_mut(&id).unwrap();
                        tf.position = at;
                        tf.rotation = Quat::from_rotation_y(std::f32::consts::PI);
                    }
                }
                audio.play_3d(AudioCue::TailorStitch, self.player_pos(), 0.9, 0.0);
            }
            _ => {}
        }
        if let Some(say) = &self.base.spec.story[self.guide.step].scene[shot].say {
            let seconds = self.base.spec.story[self.guide.step].scene[shot].seconds;
            self.guide.say = Some((say.clone(), seconds - 0.2));
        } else {
            self.guide.say = None;
        }
    }

    /// Renews what the current checkpoint remembers, keeping its place.
    pub fn save_retry_here(&mut self) {
        let old = self.guide.retry.take();
        self.save_retry(None);
        if let (Some(new), Some(old)) = (&mut self.guide.retry, old) {
            (new.step, new.task, new.place) = (old.step, old.task, old.place);
        }
    }

    fn save_retry(&mut self, place: Option<&str>) {
        let talked = (self.base.world.npcs.iter())
            .filter(|(_, n)| n.talked)
            .filter_map(|(id, _)| self.base.world.names.get(id).map(|n| n.0.clone()))
            .collect();
        self.guide.retry = Some(Retry {
            step: self.guide.step,
            task: self.guide.task,
            facts: self.director.clone(),
            talked,
            bells: self.base.world.players[&self.player_id()].bells_remaining,
            notebook: self.base.notebook.clone(),
            loot: self.base.loot.clone(),
            rift_age: (self.base.world.rift_portals.values())
                .map(|r| r.escalation_timer)
                .fold(0.0, f32::max),
            place: place.map(|m| self.marker(m)),
        });
    }

    fn begin_task(&mut self, task: &StoryTask, step_place: Option<&str>, audio: &mut impl AudioSink) {
        self.guide.begun = true;
        self.guide.spent = 0.0;
        self.guide.hints = 0;
        self.guide.amount = 0.0;
        self.guide.bang = 0.0;
        self.guide.glimpses = 0;
        (self.guide.heaves, self.guide.heave_rest) = (0, 0.0);
        self.set_fact(&format!("card_{}", task.id), true);
        let first = (self.guide.task == 0).then_some(step_place).flatten();
        if let Some(place) = task.place.as_deref().or(first) {
            self.save_retry(Some(place));
        }
        if !task.keys.is_empty() {
            let card = Some(TutorialCard {
                id: task.id.clone(),
                title_key: format!("tutorial.{}.title", task.id),
                body_key: format!("tutorial.{}.body", task.id),
                key_cap_keys: task.keys.clone(),
                progress: 0.0,
            });
            if self.guide.card_done > 0.0 {
                self.guide.next_card = card;
            } else {
                self.guide.card = card;
            }
        } else if self.guide.card_done <= 0.0 {
            self.guide.card = None;
        }
        if let Some(say) = &task.say {
            self.speak(say.clone());
        }
        if task.slow {
            self.guide.slow_left = SLOW_MAX_S;
            self.guide.slow_part = 0.0;
        }
        self.stage(&task.id, audio);
    }

    /// Brings on whatever a task needs: monsters, blackouts, doors.
    fn stage(&mut self, task: &str, audio: &mut impl AudioSink) {
        let markers = |s: &Self, m: &str| s.base.spec.markers(m).collect::<Vec<_>>();
        let pid = self.player_id();
        match task {
            "observe" => {
                let way: Vec<Vec3> = (self.base.spec.markers("tiny_way"))
                    .chain(self.base.spec.markers("tiny_stop"))
                    .collect();
                if let Some(id) = self.guide.tiny {
                    let from = self.base.spec.monsters.iter();
                    let mut from = from.filter(|m| m.name.starts_with("tiny_")).map(|m| m.position);
                    let from = from.next_back().unwrap_or(way[0]);
                    self.act(id, from, way, 1.9, -1.0);
                }
            }
            "sprint" => {
                let rush = markers(self, "pack_rush");
                for (i, id) in self.living_pack().into_iter().enumerate() {
                    let at = self.base.world.transforms[&id].position;
                    let to = rush[i % rush.len()];
                    self.act(id, at, vec![to], 4.2 + 0.2 * (i % 3) as f32, -1.0);
                }
                if let Some(id) = self.guide.stalker {
                    let at = self.base.world.transforms[&id].position;
                    self.act(id, at, vec![Vec3::new(-8.0, 0.0, -24.0)], 1.5, -1.0);
                }
            }
            "barricade" => self.set_fact("kitchen_shut", true),
            "fuse" => self.base.world.players.get_mut(&pid).unwrap().lantern_lit = true,
            "hatch" => {
                self.guide.bang = HATCH_FIRST_S;
                if let Some(&id) = self.living_pack().first() {
                    let at = self.fixture_at("hatch");
                    let (from, to) = (at - Vec3::Z * 4.0, at - Vec3::Z * 1.45);
                    self.act(id, from, vec![to], 3.0, -1.0);
                }
            }
            "crouch" => {
                self.dismiss_pack();
                if let Some(id) = self.guide.stalker {
                    self.dismiss(id);
                }
                // One searches along the houses, the other by the washing and the door.
                let beats = [markers(self, "sniff_a"), markers(self, "sniff_b")];
                for (id, mut beat) in self.living_pack().into_iter().zip(beats) {
                    let at = beat[0];
                    beat.rotate_left(1);
                    self.post(id, at, beat);
                }
            }
            // The passage is behind them; whatever was in the yard stays shut out there.
            "laundry" => self.dismiss_pack(),
            "back" => {
                self.switch_power(None);
                self.base.smash_door("door_stairs", audio);
                self.base.jam_door("door_flat", audio);
                if let Some(id) = self.guide.stalker {
                    let way = markers(self, "pass_by");
                    self.act(id, way[0], way[1..].to_vec(), 2.2, -1.0);
                }
                let (low, up) = (self.marker("house_drone"), self.marker("house_drone_up"));
                let pack = self.living_pack();
                for (i, id) in pack.into_iter().take(2).enumerate() {
                    let at = if i == 0 { low } else { up };
                    let other = if i == 0 {
                        Vec3::new(-29.4, 0.0, 16.2)
                    } else {
                        Vec3::new(-35.0, 0.0, 25.0)
                    };
                    self.post(id, at, vec![other, at]);
                }
            }
            // They came in while nobody was there, and now they stand at the only way out.
            "return" => {
                let pack = self.living_pack();
                let spare: Vec<EntityId> = pack.iter().rev().take(2).copied().collect();
                for (id, at) in spare.into_iter().zip(markers(self, "block")) {
                    let along = at + Vec3::new(1.6, 0.0, 0.3);
                    self.post(id, at, vec![along, at]);
                }
            }
            "bell" => {
                let player = self.base.world.players.get_mut(&pid).unwrap();
                player.bells_remaining = player.bells_remaining.max(2);
            }
            // The corner keeps them busy: that is where the noise was.
            "bolt" => {
                let corner = self.marker("bell_spot");
                let here: Vec<EntityId> = (self.living_pack().into_iter())
                    .filter(|id| self.player_room_has(*id))
                    .collect();
                for (i, id) in here.into_iter().enumerate() {
                    let side = Vec3::new(0.9 * i as f32, 0.0, 0.0);
                    let m = self.base.world.monsters.get_mut(&id).unwrap();
                    m.patrol_points = vec![corner + side];
                    m.patrol_index = 0;
                }
            }
            "hush" | "still" => self.walk_past_window(task),
            "upstairs" | "washers" => {
                if let Some(id) = self.guide.stalker {
                    self.dismiss(id);
                }
            }
            "parts" => {
                self.dismiss_pack();
                let player = self.base.world.players.get_mut(&pid).unwrap();
                player.bells_remaining = player.bells_remaining.max(2);
            }
            "light" => {
                let way = markers(self, "pack_lane");
                let trap = self.entity("trap_oil");
                let to = trap.map_or(self.player_pos(), |id| {
                    self.base.world.transforms[&id].position
                });
                for (i, id) in self.living_pack().into_iter().enumerate() {
                    self.post(id, way[i % way.len()], Vec::new());
                    self.hunt(id, to);
                }
                audio.play_3d(AudioCue::MonsterGrowl, way[0], 1.0, 0.0);
            }
            "chase" => {
                self.director.advance_to(PrologueBeat::StalkerChase);
                let player = self.player_pos();
                if let Some(id) = self.guide.stalker {
                    // Round the corner of the lane and close: near enough to catch a walker.
                    let gap = flat_distance(self.base.world.transforms[&id].position, player);
                    if self.base.world.monsters[&id].brain.dormant || gap > CHASE_FROM_M {
                        let at = player + Vec3::Z * CHASE_FROM_M;
                        self.act(id, at, Vec::new(), 1.0, 0.3);
                    }
                    self.base
                        .world
                        .monsters
                        .get_mut(&id)
                        .unwrap()
                        .brain
                        .chase_speed_mult = super::CHASE_HASTE;
                }
                audio.play_3d(AudioCue::MonsterGrowl, player, 0.9, 0.0);
            }
            // After a restart here it is still behind the last fence.
            "gate" => {
                let asleep = |id: &EntityId| self.base.world.monsters[id].brain.dormant;
                if let Some(id) = self.guide.stalker.filter(asleep) {
                    self.act(id, Vec3::new(-59.0, 0.0, -52.0), Vec::new(), 1.0, 0.3);
                }
            }
            "breath" => {
                let at = Vec3::new(-51.0, 0.0, -32.5);
                if let Some(id) = self.guide.stalker {
                    self.act(id, at, Vec::new(), 1.0, WAY_ROUND_S);
                }
            }
            _ => {}
        }
    }

    fn fixture_at(&self, name: &str) -> Vec3 {
        let f = self.base.spec.fixtures.iter().find(|f| f.name == name);
        f.map_or(self.player_pos(), |f| f.position)
    }

    /// The strong one walks close by a window, from south to north.
    fn walk_past(&mut self, x: f32, from: f32, to: f32, speed: f32) {
        let end = Vec3::new(x, 0.0, to);
        if let Some(id) = self.guide.stalker {
            self.act(id, Vec3::new(x, 0.0, from), vec![end], speed, -1.0);
        }
    }

    fn walk_past_window(&mut self, task: &str) {
        match task {
            "hush" => self.walk_past(-25.4, 18.5, 6.8, 1.7),
            _ => self.walk_past(-58.7, 22.0, 9.0, 1.6),
        }
    }

    /// Who stands up in a lit window is seen: a warning first, then a blow through the glass.
    fn watch_window(&mut self, window: Vec3, audio: &mut impl AudioSink) {
        self.guide.bang = (self.guide.bang - FIXED_DT).max(0.0);
        let p = &self.base.world.players[&self.player_id()];
        let careful = p.crouching && !p.lantern_lit;
        let in_view = flat_distance(self.player_pos(), window) < WINDOW_VIEW_M;
        let Some(id) = self.guide.stalker.filter(|_| !careful && in_view) else {
            return;
        };
        let at = self.base.world.transforms[&id].position;
        if self.guide.bang > 0.0 || (at.z - window.z).abs() > 1.5 {
            return;
        }
        // It strikes the glass, loses what it saw, and comes back for another look.
        self.guide.bang = 4.0;
        self.guide.amount = 0.0;
        self.guide.glimpses += 1;
        audio.play_3d(AudioCue::DoorSlam, window, 1.0, 0.0);
        self.base.visual_event(VisualEventKind::DoorSlam, window, 0.9);
        self.base.impact(0.6);
        if self.guide.glimpses > 1 {
            self.base.scripted_hurt += WINDOW_DAMAGE;
            self.base.toast("toast.still_hit");
        } else {
            self.base.toast("toast.hush_seen");
        }
        let task = self.current_task().map_or(String::new(), |t| t.id.clone());
        self.walk_past_window(&task);
    }

    /// What goes on during a task.
    fn run_task(&mut self, task: &StoryTask, audio: &mut impl AudioSink) {
        match task.id.as_str() {
            "hatch" => {
                self.guide.bang -= FIXED_DT;
                if self.guide.bang <= 0.0 {
                    self.guide.bang = CLAW_EVERY_S;
                    let at = self.fixture_at("hatch");
                    audio.play_3d(AudioCue::DoorSlam, at, 0.8, 0.1);
                    self.base.visual_event(VisualEventKind::DoorSlam, at, 0.6);
                    if flat_distance(at, self.player_pos()) < CLAW_REACH_M {
                        self.base.scripted_hurt += CLAW_DAMAGE;
                        self.base.toast("toast.hatch_claw");
                    }
                }
            }
            "yard" if self.guide.spent >= BARRICADE_HOLDS_S && !self.fact("barricade_gone") => {
                self.set_fact("barricade_gone", true);
                self.put_box("crate_barricade", Vec3::new(-20.2, 0.55, 1.75));
                self.base.smash_door("door_kitchen", audio);
                self.base.toast("toast.barricade_gone");
                let door = self.marker("kitchen_door");
                for (i, id) in self.living_pack().into_iter().take(2).enumerate() {
                    self.post(id, door - Vec3::Z * (0.8 + i as f32), Vec::new());
                    self.hunt(id, self.player_pos());
                }
            }
            "barricade" | "fuse" => {
                self.guide.bang -= FIXED_DT;
                if self.guide.bang <= 0.0 {
                    self.guide.bang = DOOR_BANG_EVERY_S;
                    let at = self.marker("kitchen_door");
                    audio.play_3d(AudioCue::DoorSlam, at, 0.7, 0.1);
                    self.base.visual_event(VisualEventKind::DoorSlam, at, 0.5);
                }
            }
            "upstairs" if !self.fact("met_stuck_boy") => {
                self.guide.bang -= FIXED_DT;
                if self.guide.bang <= 0.0 {
                    self.guide.bang = 4.0;
                    let at = Vec3::new(-31.3, 3.0, 26.5);
                    audio.play_3d(AudioCue::FootstepWood, at, 0.8, 0.1);
                }
            }
            "hush" => self.watch_window(Vec3::new(-28.0, 1.6, 12.1), audio),
            "still" => self.watch_window(Vec3::new(-57.0, 1.8, 15.2), audio),
            "chase" | "shove" | "breath" | "grille" | "past" | "gate" => self.pace_stalker(),
            "light" | "burn" => {
                self.guide.bang -= FIXED_DT;
                if self.guide.bang <= 0.0 {
                    self.guide.bang = 0.8;
                    self.call_pack();
                }
                self.hold_in_trap();
            }
            _ => {}
        }
        let cover = self.power_on("laundry") && self.player_in("laundry");
        let quiet = if cover { 0.35 } else { 1.0 };
        let courier = self.director.background == uc_core::HeroBackground::Courier;
        self.base.footstep_mult = quiet * if courier { 0.75 } else { 1.0 };
    }

    /// The pack runs to the bell on the trap first, and then for the player behind it.
    fn call_pack(&mut self) {
        let player = self.player_pos();
        let trap = self.entity("trap_oil");
        let trap = trap.map(|id| self.base.world.transforms[&id].position);
        for id in self.living_pack() {
            let m = &self.base.world.monsters[&id];
            if m.brain.dormant || m.stagger_timer > 0.0 || m.brain.attack_windup > 0.0 {
                continue;
            }
            let at = self.base.world.transforms[&id].position;
            let to = trap.filter(|t| at.z > t.z + 1.0).unwrap_or(player);
            self.hunt(id, to);
        }
    }

    /// The rope catches legs: whatever runs into the trap stumbles there. The cloth keeps the
    /// fire going.
    fn hold_in_trap(&mut self) {
        const STUMBLE_S: f32 = 1.6;
        let (rope, cloth) = (self.fact("had_item_rope"), self.fact("had_item_cloth"));
        let Some(pool) = self.entity("trap_oil") else {
            return;
        };
        let at = self.base.world.transforms[&pool].position;
        let oil = self.base.world.oil_pools.get_mut(&pool).unwrap();
        let radius = oil.radius;
        if cloth && oil.ignited && !self.director.facts.has_flag("trap_burns_long") {
            oil.burn_remaining += 5.0;
            self.director.facts.set_bool("trap_burns_long", true);
        }
        for (i, id) in self.living_pack().into_iter().enumerate().filter(|_| rope) {
            let caught = format!("caught_{i}_{}", id.index);
            let inside = flat_distance(self.base.world.transforms[&id].position, at) < radius * 0.7;
            if inside && !self.fact(&caught) {
                self.director.facts.set_bool(&caught, true);
                self.base.world.monsters.get_mut(&id).unwrap().stagger_timer = STUMBLE_S;
            }
        }
    }

    /// Close behind but fair: it gains on somebody who dawdles and never quite on a sprinter.
    fn pace_stalker(&mut self) {
        let player = self.player_pos();
        if let Some(id) = self.guide.stalker {
            let gap = flat_distance(self.base.world.transforms[&id].position, player);
            let running = self.base.world.players[&self.player_id()].sprinting;
            let haste = match gap {
                _ if !running => 1.3,
                g if g < 6.0 => 0.95,
                g if g > 16.0 => 1.3,
                _ => super::CHASE_HASTE,
            };
            let m = self.base.world.monsters.get_mut(&id).unwrap();
            m.brain.chase_speed_mult = haste;
        }
    }

    /// From 0 to 1; 1 is done.
    fn task_progress(&mut self, task: &StoryTask, input: &InputFrame) -> f32 {
        let yes = |b: bool| if b { 1.0 } else { 0.0 };
        let named = |s: &Self, name: &str| s.entity(name);
        match &task.done {
            TaskDone::Look(far) => {
                self.guide.amount += input.look_delta[0].abs() + input.look_delta[1].abs();
                self.guide.amount / far
            }
            TaskDone::Facts(all) => {
                let have = all.iter().filter(|f| self.fact(f)).count();
                have as f32 / all.len().max(1) as f32
            }
            TaskDone::Count(n, some) => {
                let ever = |f: &&String| self.fact(f) || self.fact(&format!("had_{f}"));
                some.iter().filter(ever).count() as f32 / *n as f32
            }
            TaskDone::Observe(name) => {
                let gone = named(self, name).is_none_or(|id| !self.base.world.monsters[&id].alive);
                let kind = uc_core::MonsterKind::Drone;
                let known = self.base.notebook.entries.get(&kind);
                let seen = known.map_or(0.0, |e| {
                    if e.senses_unlocked { 1.0 } else { e.observed_progress }
                });
                if gone { 1.0 } else { seen }
            }
            TaskDone::Kill(name) => {
                yes(named(self, name).is_none_or(|id| !self.base.world.monsters[&id].alive))
            }
            TaskDone::Reach(area) => yes(self.player_in(area)),
            TaskDone::Hide(seconds) => {
                let p = &self.base.world.players[&self.player_id()];
                // Below a window sill it is enough to be low and dark.
                let under_sill = matches!(task.id.as_str(), "hush" | "still") && !p.lantern_lit;
                if p.crouching && (under_sill || p.hidden_factor >= super::HIDDEN_ENOUGH) {
                    self.guide.amount += FIXED_DT;
                }
                // Somebody who walks straight on does not have to sit down for the lesson.
                let passed = self.player_in("yard_far");
                if passed { 1.0 } else { self.guide.amount / seconds }
            }
            TaskDone::LanternOut => {
                yes(!self.base.world.players[&self.player_id()].lantern_lit || self.player_in("yard_far"))
            }
            TaskDone::ThrowBell => {
                let rung = self.base.world.bell_decoys.values().any(|b| b.grounded);
                let empty = self.base.world.players[&self.player_id()].bells_remaining == 0;
                yes(rung || empty)
            }
            TaskDone::PackBurned(limit) => {
                let all = self.living_pack().is_empty();
                if all { 1.0 } else { self.guide.spent / limit }
            }
        }
    }

    /// The person the current task sends the player to.
    pub(super) fn person_wanted(&self) -> Option<EntityId> {
        match &self.current_task()?.goal {
            Some(GoalPoint::Person(name)) => self.entity(name),
            _ => None,
        }
    }

    pub(super) fn guide_goal(&self) -> Option<(String, Option<Vec3>)> {
        if !self.guide.active || self.guide.scene.is_some() {
            return None;
        }
        let task = self.current_task()?;
        let world = &self.base.world;
        let at = task.goal.as_ref().and_then(|goal| match goal {
            GoalPoint::Marker(m) => self.base.spec.nearest_marker(m, self.player_pos(), 0.0),
            GoalPoint::Person(name) | GoalPoint::Monster(name) => {
                self.entity(name).map(|id| world.transforms[&id].position)
            }
            GoalPoint::Fixture(name) => {
                let f = self.base.spec.fixtures.iter().find(|f| f.name == *name);
                f.map(|f| f.position)
            }
        });
        Some((task.goal_key.clone(), at))
    }

    /// Which track belongs to this moment.
    fn music_slot(&self) -> Option<MusicSlot> {
        let step = self.base.spec.story.get(self.guide.step);
        let task = self.current_task().map_or("", |t| t.id.as_str());
        Some(match (step.map_or("quarantine", |s| s.id.as_str()), task) {
            ("wake" | "coffee" | "errand", _) => MusicSlot::Cafe,
            ("small", _) => MusicSlot::SmallOne,
            ("rift", _) => MusicSlot::Rift,
            ("run", "stove" | "fuse" | "backdoor" | "yard") => MusicSlot::Hide,
            ("run", _) => MusicSlot::Run,
            ("hide", "home" | "eat") => MusicSlot::SafeRoom,
            ("hide" | "lure", _) => MusicSlot::Hide,
            ("trap", _) => MusicSlot::Trap,
            ("strong" | "chase", _) => MusicSlot::Chase,
            ("tailors", _) | ("quarantine", "captain") => MusicSlot::Tailors,
            _ => MusicSlot::Threshold,
        })
    }

    /// The sound of the place while nothing hunts the player.
    pub(super) fn guide_mood(&mut self) {
        let step = self.base.spec.story.get(self.guide.step).map_or("", |s| s.id.as_str());
        let task = self.current_task().map_or("", |t| t.id.as_str());
        self.base.calm_mood = match (step, self.guide.scene) {
            ("rift", Some(play)) if play.shot == 0 => {
                let first = self.base.spec.story[self.guide.step].scene[0].seconds;
                if play.time >= first - HUSH_S { MusicState::Hush } else { MusicState::Cafe }
            }
            ("rift", Some(_)) => MusicState::Panic,
            ("run", _) if matches!(task, "" | "sprint") => MusicState::Panic,
            _ if self.guide.daylight <= 0.5 => MusicState::Calm,
            _ if self.player_in("cafe") => MusicState::Cafe,
            _ => MusicState::Street,
        };
    }

    /// What the strip on the screen shows.
    fn carried(&self) -> Vec<(ItemKind, u32)> {
        let items = self.items();
        let count = |start: &str| items.iter().filter(|i| i.starts_with(start)).count() as u32;
        let bells = self.base.world.players[&self.player_id()].bells_remaining;
        let bells = if self.guide.step < 4 { 0 } else { bells };
        let all = [
            (ItemKind::Key, count("item_key")),
            (ItemKind::Fuse, count("item_fuse")),
            (ItemKind::OilCan, count("item_oil")),
            (ItemKind::Cloth, count("item_cloth")),
            (ItemKind::Bell, bells),
            (ItemKind::Bandage, count("item_bandage")),
        ];
        all.into_iter().filter(|(_, n)| *n > 0).collect()
    }

    pub(super) fn guide_hud(&mut self) {
        let (slot, carried) = (self.music_slot(), self.carried());
        let hint = self.current_task().and_then(|t| t.hints.get(self.guide.hints.checked_sub(1)?));
        let hint = hint.cloned();
        let g = &self.guide;
        let hud = &mut self.base.hud;
        hud.daylight = g.daylight;
        hud.letterbox = smooth(g.letterbox);
        hud.skip_progress = (g.skip / SKIP_HOLD_S).min(1.0);
        hud.subtitle_key = g.say.as_ref().map(|(key, _)| key.clone());
        hud.time_scale = if g.slow_left > 0.0 { SLOW_RATE } else { 1.0 };
        hud.music_slot = slot;
        hud.items = carried;
        hud.hint_key = hint;
        hud.tutorial = g.card.clone().filter(|_| g.scene.is_none());
    }

    // ---------------------------------------------------------------- checkpoints

    pub(super) fn take_retry(&mut self) -> Option<GuideRetry> {
        self.guide.retry.take().map(GuideRetry)
    }

    /// Puts a fresh session at the start of a saved task.
    pub(super) fn apply_retry(&mut self, GuideRetry(r): GuideRetry) {
        self.director = r.facts.clone();
        self.base.notebook = r.notebook.clone();
        let pid = self.player_id();
        self.base.world.players.get_mut(&pid).unwrap().bells_remaining = r.bells.max(1);
        for (id, npc) in &mut self.base.world.npcs {
            let name = self.base.world.names.get(id).map_or("", |n| n.0.as_str());
            npc.talked = r.talked.iter().any(|t| t == name);
        }
        self.base.loot = r.loot.clone();
        self.enter(r.step, r.task, r.place);
        for rift in self.base.world.rift_portals.values_mut().filter(|x| x.active) {
            // Dying again and again never ends the story by itself.
            rift.escalation_timer = r.rift_age.min(rift.max_escalation * 0.9);
        }
        self.guide.retry = Some(r);
    }

    /// Starts at step `n` (0 to 12), as if everything before it had been done.
    pub fn jump_to_step(&mut self, n: usize) {
        let locale = self.base.hud.locale;
        let fresh = Self::new(
            self.base.spec.clone(),
            self.dialogue.clone(),
            self.director.background,
            self.base.seed,
        );
        *self = fresh;
        self.base.hud.locale = locale;
        if !self.guide.active {
            return;
        }
        let n = n.min(self.base.spec.story.len() - 1);
        let before: Vec<String> = (self.base.spec.story[..n].iter())
            .flat_map(|s| &s.tasks)
            .flat_map(|t| facts_of(&t.done))
            .collect();
        for fact in before {
            self.set_fact(&fact, true);
            if let Some(id) = fact.strip_prefix("met_").and_then(|who| self.entity(who))
                && let Some(npc) = self.base.world.npcs.get_mut(&id)
            {
                npc.talked = true;
            }
        }
        if n == 9 {
            // The fire the strong one walks through.
            self.pour_trap(Vec3::new(-58.9, 0.0, 6.0));
            let pool = self.entity("trap_oil").unwrap();
            self.base
                .light_pool(pool, &mut uc_audio::HeadlessAudioSink::new());
        }
        let step = &self.base.spec.story[n];
        let first = step.tasks.first().and_then(|t| t.place.clone());
        let place = first.or(step.place.clone());
        let place = place.map(|m| self.marker(&m));
        self.enter(n, 0, place);
        self.save_retry(None);
        if let Some(r) = &mut self.guide.retry {
            r.place = place;
        }
        self.sync_hud();
    }

    /// Makes the level look the way it does when everything before this task is done.
    fn enter(&mut self, step: usize, task: usize, place: Option<Vec3>) {
        let mut audio = uc_audio::HeadlessAudioSink::new();
        let story = self.base.spec.story.clone();
        let earlier: Vec<&StoryTask> = (story[..step].iter().flat_map(|s| &s.tasks))
            .chain(story[step].tasks.iter().take(task))
            .collect();
        let passed = |id: &str| earlier.iter().any(|t| t.id == id);

        let fixtures = self.base.spec.fixtures.clone();
        let used: Vec<&FixtureSpec> = (fixtures.iter())
            .filter(|f| {
                !f.repeat
                    && !f.gives.is_empty()
                    && (self.fact(&f.used_fact()) || f.gives.iter().any(|g| self.fact(g)))
            })
            .collect();
        for f in &used {
            self.set_fact(&f.used_fact(), true);
            self.settle_fixture(f);
            if let Some(door) = &f.opens {
                self.base.unlock_door(door, &mut audio);
            }
        }
        for f in &used {
            for item in &f.spends {
                self.set_fact(item, false);
            }
        }
        for t in &earlier {
            if let TaskDone::Reach(area) = &t.done {
                let doors = self.base.spec.doors.clone();
                for d in doors.iter().filter(|d| d.slams_in.as_ref() == Some(area)) {
                    self.base.jam_door(&d.name, &mut audio);
                }
            }
        }
        if passed("barricade") || passed("sprint") {
            self.set_fact("kitchen_shut", true);
        }
        if step == 7 && passed("deadlock") || step > 7 {
            self.switch_power(None);
            self.base.smash_door("door_stairs", &mut audio);
            self.base.jam_door("door_flat", &mut audio);
        }
        if passed("panel") {
            self.switch_power(Some("laundry"));
        }
        if let Some(id) = self.guide.tiny.filter(|_| step > 2) {
            self.dismiss(id);
        }
        if step >= 4 {
            self.guide.seated = step == 4;
        }
        if step >= 2 && step != 4 {
            self.stand_up();
        }
        if step > 4 {
            self.director.advance_to(PrologueBeat::RiftOpens);
            self.director.rift_active = true;
            self.show_rift(1.0);
            self.rift_sound_played = true;
            self.drone_out = true;
            self.siren_sounded = true;
            self.gates_shut = true;
            self.base.move_siren_gates(false);
            self.life.evacuate(&mut self.base.world);
            self.guide.dark = true;
            self.guide.daylight = 0.0;
        }
        if step == 5 {
            let out: Vec<Vec3> = self.base.spec.markers("pack_out").collect();
            for (i, id) in self.living_pack().into_iter().enumerate() {
                self.act(id, out[i % out.len()], Vec::new(), 1.0, -1.0);
            }
        }
        if step > 10 {
            self.director.advance_to(PrologueBeat::StalkerChase);
        }
        if step > 9 {
            for id in self.living_pack() {
                uc_ai::kill_monster(self.base.world.monsters.get_mut(&id).unwrap());
                let at = &mut self.base.world.transforms.get_mut(&id).unwrap().position;
                at.y = SHELTER_Y;
            }
        }
        if step == 12 {
            self.director.advance_to(PrologueBeat::TailorsArrive);
            self.stalker_settled = true;
            if let Some(id) = self.guide.stalker {
                uc_ai::kill_monster(self.base.world.monsters.get_mut(&id).unwrap());
            }
        }
        if let Some(at) = place {
            let pid = self.player_id();
            let at = at.with_y(self.base.spec.floor_at(at) + 0.02);
            self.base.world.transforms.get_mut(&pid).unwrap().position = at;
            self.base.last_ground = at;
        }
        self.show_helped(true);
        self.guide.step = step;
        self.guide.task = task;
        self.guide.begun = false;
        self.guide.scene = None;
        self.guide.scene_over = task > 0;
        self.base.visual_events.clear();
        self.base.hud.last_toast_key = None;
    }
}

/// A checkpoint on its way into a fresh session.
pub(super) struct GuideRetry(Retry);
