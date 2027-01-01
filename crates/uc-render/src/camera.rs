//! Smooth motion between simulation ticks: interpolated world copy and follow camera.
//! Visual only: nothing here is ever written back into the simulation.

use std::collections::BTreeMap;

use uc_core::{EntityId, Quat, Vec3};
use uc_ecs::{Transform3D, World};
use uc_physics::PhysicsBackend;
use uc_sim::prologue::CinematicShot;

mod layers;

pub(crate) use layers::{CameraLayers, Motion, Offset};
use layers::Spring;

/// Anything that moves further than this in one tick was teleported, not walked.
/// This also snaps a dead monster that the simulation parks far below the ground.
const TELEPORT_DISTANCE: f32 = 1.5;

/// Draws the world part-way between the last two ticks, so motion is smooth at any refresh rate.
#[derive(Default)]
pub(crate) struct WorldInterpolator {
    previous: BTreeMap<EntityId, Transform3D>,
    current: BTreeMap<EntityId, Transform3D>,
    drawn: Option<World>,
}

impl WorldInterpolator {
    /// Call right before each simulation tick.
    pub(crate) fn before_tick(&mut self, world: &World) {
        self.previous.clone_from(&world.transforms);
    }

    /// Call once after the last tick of a frame.
    pub(crate) fn after_ticks(&mut self, world: &World) {
        self.current.clone_from(&world.transforms);
        self.drawn = Some(world.clone());
    }

    /// Forgets the past, so nothing slides across the map after a restart.
    pub(crate) fn reset(&mut self, world: &World) {
        self.before_tick(world);
        self.after_ticks(world);
    }

    /// The world `alpha` (0 to 1) of the way from the previous tick to the current one.
    pub(crate) fn world_at(&mut self, alpha: f32) -> Option<&mut World> {
        let drawn = self.drawn.as_mut()?;
        for (id, now) in &self.current {
            let blended = match self.previous.get(id) {
                Some(before) => blend(before, now, alpha),
                None => *now,
            };
            drawn.transforms.insert(*id, blended);
        }
        Some(drawn)
    }
}

fn blend(before: &Transform3D, now: &Transform3D, alpha: f32) -> Transform3D {
    if before == now || before.position.distance(now.position) > TELEPORT_DISTANCE {
        return *now;
    }
    Transform3D {
        position: before.position.lerp(now.position, alpha),
        rotation: before.rotation.slerp(now.rotation, alpha),
        scale: before.scale.lerp(now.scale, alpha),
    }
}

/// What the follow camera needs to know about the player this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CameraSubject {
    pub(crate) feet: Vec3,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) crouching: bool,
    /// What the camera layers add this frame.
    pub(crate) offset: Offset,
    /// At a table or on a bench: the camera comes closer and lower.
    pub(crate) seated: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CameraView {
    pub(crate) eye: Vec3,
    pub(crate) target: Vec3,
    pub(crate) fov_y_deg: f32,
    /// Clockwise tilt in degrees.
    pub(crate) roll_deg: f32,
    /// The lens is so close that the player's own body would fill the picture.
    pub(crate) inside_player: bool,
    /// Length of the camera arm with the shoulder. Gets shorter at once when a wall is hit.
    pub(crate) reach: f32,
}

impl CameraView {
    /// The upward direction of the tilted picture, for `Mat4::look_at_rh`.
    pub(crate) fn up(&self) -> Vec3 {
        let forward = (self.target - self.eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let (sin, cos) = self.roll_deg.to_radians().sin_cos();
        right.cross(forward) * cos + right * sin
    }
}

/// How closed in a place is. Shared by the camera and the sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Surroundings {
    /// 1 under a ceiling, 0 under the sky.
    pub(crate) indoors: f32,
    /// 1 in a corridor, 0 where there is room to all sides.
    pub(crate) tight: f32,
}

impl Surroundings {
    /// Feels for a ceiling and walls around a point at chest height.
    pub(crate) fn probe(physics: &impl PhysicsBackend, chest: Vec3) -> Self {
        let covered = [(0.0, 0.0), (0.7, 0.0), (-0.7, 0.0), (0.0, 0.7), (0.0, -0.7)]
            .into_iter()
            .filter(|(x, z)| {
                let from = chest + Vec3::new(*x, 0.0, *z);
                physics.raycast(from, Vec3::Y, CEILING_REACH).is_some()
            })
            .count();
        let free = |angle: f32| {
            let dir = Vec3::new(angle.cos(), 0.0, angle.sin());
            physics.raycast(chest, dir, WIDE_ROOM).map_or(WIDE_ROOM, |hit| hit.distance)
        };
        let width = (0..4)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                free(angle) + free(angle + std::f32::consts::PI)
            })
            .fold(f32::INFINITY, f32::min);
        Self {
            // A lamp or an awning over one ray is not a ceiling.
            indoors: if covered >= 3 { 1.0 } else { 0.0 },
            tight: ((WIDE_ROOM - width) / (WIDE_ROOM - NARROW_ROOM)).clamp(0.0, 1.0),
        }
    }

    fn approach(&mut self, goal: Self, dt: f32) {
        let k = damp(SPACE_RATE, dt);
        self.indoors += (goal.indoors - self.indoors) * k;
        self.tight += (goal.tight - self.tight) * k;
    }
}

const CEILING_REACH: f32 = 4.0;
/// Walls this far apart do not matter any more, and at this distance they matter fully.
const WIDE_ROOM: f32 = 5.0;
const NARROW_ROOM: f32 = 2.4;
/// Going in or out takes the camera a bit under a second.
const SPACE_RATE: f32 = 3.5;

/// Over-the-shoulder camera. Looking around is immediate, following trails a little,
/// walls push it in at once, and it drifts back out slowly.
#[derive(Clone, Debug, Default)]
pub(crate) struct FollowCamera {
    state: Option<CameraState>,
}

#[derive(Clone, Copy, Debug)]
struct CameraState {
    feet: Vec3,
    height: f32,
    shoulder: f32,
    arm: f32,
    /// Seconds since a wall last held the camera in.
    clear_secs: f32,
    fov: f32,
    /// 0 standing, 1 seated, and in between while getting up or sitting down.
    seat: f32,
    space: Surroundings,
    /// Part of the layers' shift there is room for.
    room: f32,
    /// Speed at which the arm and the shoulder give way to a corner that is coming.
    pull: Spring,
    squeeze: Spring,
    /// The body is left out of the picture until the lens is clearly away again.
    hidden: bool,
}

/// Distance behind the hero, distance to the side and extra view in a room and in a corridor.
const ROOM: [f32; 3] = [2.05, 0.50, 3.0];
const CORRIDOR: [f32; 3] = [1.55, 0.38, 6.0];
/// Nearer than the first the hero's body disappears; beyond the second it comes back.
const HIDE_BODY_M: (f32, f32) = (0.52, 0.68);

const ARM_LENGTH: f32 = 3.1;
const SHOULDER_OFFSET: f32 = 0.62;
const STAND_HEIGHT: f32 = 1.55;
const CROUCH_HEIGHT: f32 = 1.0;
const BASE_FOV: f32 = 65.0;
/// Seated: just above the hero's eyes, so the lens passes over chair backs and cups.
const SEAT_HEIGHT: f32 = 1.34;
const SEAT_ARM: f32 = 1.2;
const SEAT_SHOULDER: f32 = 0.44;
const SEAT_FOV: f32 = 56.0;
/// The seated lens never sinks below this, which is above chair backs and table tops.
const SEAT_LOWEST: f32 = 1.08;
/// Getting up takes about a second.
const SEAT_RATE: f32 = 3.6;
/// Half size of the box kept free around the lens: a little more than the near plane at 0.2 m.
const LENS_HALF: [f32; 2] = [0.28, 0.17];
const WALL_MARGIN: f32 = 0.12;
/// Waits this long after a wall is gone, so a row of posts does not pump the camera.
const EASE_OUT_DELAY: f32 = 0.18;
const MAX_TRAIL: f32 = 0.35;
/// Angles to the side at which the camera feels for corners, where that stops to matter, and how
/// quickly it gives way.
const FEELERS: [f32; 4] = [0.10, 0.22, 0.36, 0.52];
const FEELER_REACH: f32 = 0.65;
const FEELER_RATE: f32 = 16.0;

fn damp(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// How far from `from` along the unit vector `dir` a point can go, up to `max`, while staying
/// `margin` metres off the surface it is heading for. Grazing hits therefore stop it earlier.
fn clear_distance(physics: &impl PhysicsBackend, from: Vec3, dir: Vec3, max: f32, margin: f32) -> f32 {
    // Even at a shallow angle, look far enough ahead to notice the wall before touching it.
    match physics.raycast(from, dir, max + margin * 4.0) {
        Some(hit) => {
            let facing = dir.dot(hit.normal).abs().max(0.25);
            (hit.distance - margin / facing).clamp(0.0, max)
        }
        None => max,
    }
}

impl FollowCamera {
    /// Jump straight to the subject on the next update.
    pub(crate) fn reset(&mut self) {
        self.state = None;
    }

    pub(crate) fn update(
        &mut self,
        physics: &impl PhysicsBackend,
        subject: CameraSubject,
        dt: f32,
    ) -> CameraView {
        let height = if subject.crouching { CROUCH_HEIGHT } else { STAND_HEIGHT };
        let forward = Vec3::new(
            -subject.yaw.sin() * subject.pitch.cos(),
            subject.pitch.sin(),
            -subject.yaw.cos() * subject.pitch.cos(),
        );
        let right = Vec3::new(subject.yaw.cos(), 0.0, -subject.yaw.sin());
        let up = right.cross(forward);

        let snapped = self
            .state
            .is_none_or(|s| s.feet.distance(subject.feet) > TELEPORT_DISTANCE);
        let mut state = match self.state {
            Some(state) if !snapped => state,
            _ => CameraState {
                feet: subject.feet,
                height,
                shoulder: SHOULDER_OFFSET,
                arm: ARM_LENGTH,
                clear_secs: EASE_OUT_DELAY,
                fov: BASE_FOV,
                seat: if subject.seated { 1.0 } else { 0.0 },
                space: Surroundings::probe(physics, subject.feet + Vec3::Y * 1.2),
                room: 1.0,
                pull: Spring::default(),
                squeeze: Spring::default(),
                hidden: false,
            },
        };
        state.space.approach(Surroundings::probe(physics, subject.feet + Vec3::Y * 1.2), dt);

        state.feet = state.feet.lerp(subject.feet, damp(16.0, dt));
        // A chair is left with one step to the side; the camera may trail that a bit longer.
        let max_trail = MAX_TRAIL + state.seat;
        state.feet = subject.feet + (state.feet - subject.feet).clamp_length_max(max_trail);
        let seat_goal = if subject.seated { 1.0 } else { 0.0 };
        state.seat += (seat_goal - state.seat) * damp(SEAT_RATE, dt);
        if (state.seat - seat_goal).abs() < 0.001 {
            state.seat = seat_goal;
        }
        state.height += (height - state.height) * damp(12.0, dt);
        let mix = |standing: f32, seated: f32| standing + (seated - standing) * state.seat;
        // Closer over the shoulder between walls, and closer still in a corridor.
        let inside = |open: f32, which: usize| {
            let Surroundings { indoors, tight } = state.space;
            let room = ROOM[which] + (CORRIDOR[which] - ROOM[which]) * tight;
            // A lane between tall walls is half a corridor, even under the sky.
            open + (room - open) * indoors.max(tight * 0.5)
        };
        let (eye_height, arm_length, shoulder_length) = (
            mix(state.height, SEAT_HEIGHT),
            mix(inside(ARM_LENGTH, 0), SEAT_ARM),
            mix(inside(SHOULDER_OFFSET, 1), SEAT_SHOULDER),
        );

        // Head: always in the open, because the player's body is there. Every check starts from it.
        let head = subject.feet + Vec3::Y * eye_height;
        let trail = state.feet - subject.feet;
        let trail_len = trail.length();
        let mut anchor = head;
        if trail_len > 1e-4 {
            let dir = trail / trail_len;
            anchor += dir * clear_distance(physics, head, dir, trail_len, LENS_HALF[0]);
        }

        // Shoulder: slide back towards the head when a wall is beside the player.
        let along = Vec3::new(right.z, 0.0, -right.x) * LENS_HALF[1];
        let shoulder_free = [Vec3::ZERO, along, -along]
            .into_iter()
            .map(|offset| {
                clear_distance(physics, anchor + offset, right, shoulder_length, LENS_HALF[0])
            })
            .fold(shoulder_length, f32::min);
        // The same feelers as for the arm below, for door frames beside the hero.
        let mut beside = shoulder_free;
        for turn in FEELERS {
            for side in [-1.0, 1.0] {
                let dir = Quat::from_rotation_y(side * turn) * right;
                let free = clear_distance(physics, anchor, dir, shoulder_length, LENS_HALF[0]);
                beside = beside.min(free + (shoulder_length - free) * turn / FEELER_REACH);
            }
        }
        if beside < state.shoulder {
            let rate = FEELER_RATE;
            state.shoulder = state.squeeze.glide(state.shoulder, beside, rate, dt);
        } else {
            state.squeeze = Spring::default();
            state.shoulder += (beside - state.shoulder) * damp(5.0, dt);
        }
        state.shoulder = state.shoulder.min(shoulder_free);
        let pivot = anchor + right * state.shoulder;

        // Arm: the shortest free distance among the lens centre and its four corners.
        let mut allowed = arm_length;
        let corners = [(0.0, 0.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
        for (sx, sy) in corners {
            let end = -forward * arm_length + right * (LENS_HALF[0] * sx) + up * (LENS_HALF[1] * sy);
            let reach = end.length();
            let free = clear_distance(physics, pivot, end / reach, reach, WALL_MARGIN);
            allowed = allowed.min(free * arm_length / reach);
        }
        // Looking up lowers the lens. When seated, come closer instead of sinking into the chair.
        if state.seat > 0.0 && forward.y > 0.01 {
            let room = (eye_height - SEAT_LOWEST).max(0.0) / forward.y;
            allowed = allowed.min(room + (1.0 - state.seat) * arm_length);
        }
        // Feelers to both sides notice a corner before the lens swings into it, so the camera
        // comes closer on the way there instead of jumping at the last moment.
        let mut ahead = allowed;
        for side in [-1.0, 1.0] {
            for turn in FEELERS {
                for tilt in [-0.12, 0.12] {
                    let back = -forward + up * tilt;
                    let back = (Quat::from_rotation_y(side * turn) * back).normalize();
                    let free = clear_distance(physics, pivot, back, arm_length, WALL_MARGIN);
                    ahead = ahead.min(free + (arm_length - free) * turn / FEELER_REACH);
                }
            }
        }
        if ahead < state.arm {
            state.arm = state.pull.glide(state.arm, ahead, FEELER_RATE, dt);
            state.clear_secs = 0.0;
        } else {
            state.pull = Spring::default();
            state.clear_secs += dt;
            if state.clear_secs >= EASE_OUT_DELAY {
                state.arm += (ahead - state.arm) * damp(3.2, dt);
            }
        }
        // Whatever the feelers say, never behind a wall.
        state.arm = state.arm.min(allowed);

        let fov = mix(BASE_FOV + inside(0.0, 2), SEAT_FOV);
        state.fov += (fov - state.fov) * damp(6.0, dt);

        // Layers last, as one shift of the lens that stops short of any wall. They pull back
        // less between walls and hardly move somebody who sits.
        let layer = subject.offset;
        let calm = 1.0 - 0.85 * state.seat;
        let back = layer.back * (1.0 - 0.45 * state.space.indoors - 0.3 * state.space.tight);
        let base = pivot - forward * state.arm;
        let shift = (right * layer.side + up * layer.up - forward * back) * calm;
        let length = shift.length();
        let mut eye = base;
        if length > 1e-5 {
            let dir = shift / length;
            let free = corners
                .into_iter()
                .map(|(sx, sy)| base + right * (LENS_HALF[0] * sx) + up * (LENS_HALF[1] * sy))
                .map(|from| clear_distance(physics, from, dir, length, WALL_MARGIN))
                .fold(length, f32::min);
            let room = free / length;
            state.room = if room < state.room {
                room
            } else {
                state.room + (room - state.room) * damp(6.0, dt)
            };
            eye += shift * state.room;
        }
        let gap = eye.distance(head);
        state.hidden = gap < if state.hidden { HIDE_BODY_M.1 } else { HIDE_BODY_M.0 };
        let hidden = state.hidden;
        let reach = state.arm + state.shoulder;
        let fov_y_deg = state.fov + layer.fov * calm;
        self.state = Some(state);
        CameraView {
            eye,
            target: eye + forward * 4.5,
            fov_y_deg,
            roll_deg: layer.roll * calm,
            inside_player: hidden,
            reach,
        }
    }

    /// How closed in the hero is right now, smoothed.
    pub(crate) fn surroundings(&self) -> Surroundings {
        self.state.map_or(Surroundings::default(), |s| s.space)
    }
}

/// Seconds the picture takes to return from the last shot to the player.
const LEAVE_SECS: f32 = 0.6;
/// Beyond this the way back would be a rush through the scenery, so the picture cuts instead.
const LEAVE_REACH: f32 = 14.0;
/// Largest tilt of the hand-held sway, in radians (about a sixth of a degree).
const SWAY: f32 = 0.003;

/// Plays the simulation's shots smoothly and hands the picture back to the follow camera.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShotCamera {
    before: Option<CinematicShot>,
    now: Option<CinematicShot>,
    /// The last picture of the shot that just ended, and the seconds since then.
    leaving: Option<(CameraView, f32)>,
    shown: Option<CameraView>,
    time: f32,
}

fn hard_cut(a: &CinematicShot, b: &CinematicShot) -> bool {
    a.shot != b.shot
}

impl ShotCamera {
    /// Call after every simulation tick with the shot it wants.
    pub(crate) fn after_tick(&mut self, shot: Option<CinematicShot>) {
        self.before = self.now.or(shot);
        if self.now.is_some() && shot.is_none() {
            self.leaving = self.shown.take().map(|view| (view, 0.0));
        }
        self.now = shot;
        if shot.is_some() {
            self.leaving = None;
        }
    }

    pub(crate) fn playing(&self) -> bool {
        self.now.is_some()
    }

    /// The picture to show. `follow` is the ordinary camera, already up to date.
    pub(crate) fn view(
        &mut self,
        physics: &impl PhysicsBackend,
        follow: CameraView,
        alpha: f32,
        dt: f32,
        steady: bool,
    ) -> CameraView {
        self.time += dt;
        if let Some(now) = self.now {
            let from = self.before.filter(|b| !hard_cut(b, &now)).unwrap_or(now);
            let mut view = CameraView {
                eye: from.eye.lerp(now.eye, alpha),
                target: from.target.lerp(now.target, alpha),
                fov_y_deg: from.fov_y_deg + (now.fov_y_deg - from.fov_y_deg) * alpha,
                roll_deg: 0.0,
                inside_player: false,
                reach: 0.0,
            };
            if !steady {
                view.target = self.sway(&view);
            }
            self.shown = Some(view);
            return view;
        }
        let Some((last, age)) = &mut self.leaving else {
            return follow;
        };
        *age += dt;
        let t = (*age / LEAVE_SECS).clamp(0.0, 1.0);
        let way = follow.eye - last.eye;
        let distance = way.length();
        let blocked = distance > 0.01
            && physics.raycast(last.eye, way / distance, distance).is_some();
        if t >= 1.0 || distance > LEAVE_REACH || blocked {
            self.leaving = None;
            return follow;
        }
        let k = t * t * (3.0 - 2.0 * t);
        // Turn along the shorter arc instead of moving the target point, which could pass
        // through the lens when the two cameras look in opposite directions.
        let look = |v: &CameraView| (v.target - v.eye).normalize_or(Vec3::NEG_Z);
        let (a, b) = (look(last), look(&follow));
        let turn = uc_core::Quat::IDENTITY.slerp(uc_core::Quat::from_rotation_arc(a, b), k);
        let eye = last.eye.lerp(follow.eye, k);
        CameraView {
            eye,
            target: eye + turn * a * 4.5,
            fov_y_deg: last.fov_y_deg + (follow.fov_y_deg - last.fov_y_deg) * k,
            roll_deg: follow.roll_deg * k,
            inside_player: follow.inside_player && k > 0.8,
            reach: follow.reach,
        }
    }

    /// A hand that cannot hold quite still: slow, uneven and barely visible.
    fn sway(&self, view: &CameraView) -> Vec3 {
        let way = view.target - view.eye;
        let forward = way.normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let t = self.time;
        let x = (t * 0.83).sin() * 0.6 + (t * 1.71 + 1.3).sin() * 0.4;
        let y = (t * 0.67 + 0.7).sin() * 0.6 + (t * 1.39 + 2.1).sin() * 0.4;
        view.target + (right * x + up * y * 0.7) * way.length() * SWAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uc_core::WorldId;
    use uc_physics::RapierPhysics;

    const DT: f32 = 1.0 / 144.0;

    fn subject(feet: Vec3) -> CameraSubject {
        CameraSubject { feet, yaw: 0.0, pitch: 0.0, crouching: false, offset: Offset::default(), seated: false }
    }

    #[test]
    fn interpolates_walking_but_not_teleports_or_new_entities() {
        let mut world = World::new(WorldId(1));
        let walker = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        let jumper = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        let mut interp = WorldInterpolator::default();
        interp.before_tick(&world);
        world.transforms.get_mut(&walker).unwrap().position.x = 0.1;
        world.transforms.get_mut(&jumper).unwrap().position.x = 9.0;
        let newcomer = world.spawn(Transform3D::from_translation(Vec3::new(3.0, 0.0, 0.0)));
        interp.after_ticks(&world);

        let drawn = interp.world_at(0.5).expect("synced");
        assert!((drawn.transforms[&walker].position.x - 0.05).abs() < 1e-6);
        assert_eq!(drawn.transforms[&jumper].position.x, 9.0);
        assert_eq!(drawn.transforms[&newcomer].position.x, 3.0);
        // The simulation's own copy is untouched.
        assert_eq!(world.transforms[&walker].position.x, 0.1);
    }

    #[test]
    fn camera_pulls_in_at_once_and_eases_out_slowly() {
        let mut physics = RapierPhysics::new();
        // Yaw 0 looks along -Z, so the camera sits at +Z. The wall face is 1.2 m behind the player.
        physics.add_removable_box("wall", Vec3::new(0.0, 2.0, 1.7), Vec3::new(6.0, 2.0, 0.5));
        physics.refresh_queries();
        let mut camera = FollowCamera::default();
        let view = camera.update(&physics, subject(Vec3::ZERO), DT);
        assert!(view.eye.z < 1.2 - 0.1, "camera clipped the wall: {:?}", view.eye);

        physics.remove_collider("wall");
        physics.refresh_queries();
        let before = view.eye.z;
        let next = camera.update(&physics, subject(Vec3::ZERO), DT).eye.z;
        assert!(next - before < 0.05, "camera must not jump back out");
        for _ in 0..(144 * 3) {
            camera.update(&physics, subject(Vec3::ZERO), DT);
        }
        let settled = camera.update(&physics, subject(Vec3::ZERO), DT).eye.z;
        assert!(settled > ARM_LENGTH - 0.05);
    }

    fn shot(x: f32, shot: u32) -> Option<CinematicShot> {
        let eye = Vec3::new(x, 2.0, 0.0);
        Some(CinematicShot { eye, target: eye + Vec3::NEG_Z * 5.0, fov_y_deg: 40.0, shot })
    }

    fn follow() -> CameraView {
        let eye = Vec3::new(3.0, 1.6, 1.0);
        CameraView { eye, target: eye + Vec3::X * 4.5, fov_y_deg: 65.0, roll_deg: 0.0, inside_player: false, reach: 0.0 }
    }

    #[test]
    fn shots_glide_within_themselves_and_cut_between_each_other() {
        let physics = RapierPhysics::new();
        let mut camera = ShotCamera::default();
        let eye_x = |camera: &mut ShotCamera| camera.view(&physics, follow(), 0.5, DT, true).eye.x;
        camera.after_tick(shot(0.0, 1));
        assert_eq!(eye_x(&mut camera), 0.0);
        camera.after_tick(shot(0.1, 1));
        assert!((eye_x(&mut camera) - 0.05).abs() < 1e-6);
        camera.after_tick(shot(8.0, 2));
        assert_eq!(eye_x(&mut camera), 8.0, "nothing may be blended across a cut");
    }

    #[test]
    fn leaving_a_shot_is_soft_unless_something_is_in_the_way() {
        let mut physics = RapierPhysics::new();
        let mut camera = ShotCamera::default();
        let play = |camera: &mut ShotCamera, physics: &RapierPhysics| {
            camera.after_tick(shot(0.0, 1));
            let last = camera.view(physics, follow(), 1.0, DT, true);
            camera.after_tick(None);
            last
        };
        let mut previous = play(&mut camera, &physics);
        let steps = (LEAVE_SECS / DT).ceil() as usize + 1;
        for _ in 0..steps {
            let view = camera.view(&physics, follow(), 1.0, DT, true);
            assert!(view.eye.distance(previous.eye) < 0.06, "the picture jumped");
            previous = view;
        }
        assert_eq!(previous.eye, follow().eye);

        // A wall between the shot and the player: cut at once.
        physics.add_static_box(Vec3::new(1.5, 2.0, 0.5), Vec3::new(0.1, 3.0, 3.0));
        physics.refresh_queries();
        play(&mut camera, &physics);
        assert_eq!(camera.view(&physics, follow(), 1.0, DT, true).eye, follow().eye);
    }

    #[test]
    fn seated_camera_stays_close_and_above_the_furniture_then_rises() {
        let mut physics = RapierPhysics::new();
        // A window pane 0.9 m behind the chair.
        physics.add_static_box(Vec3::new(0.0, 2.0, 1.0), Vec3::new(4.0, 2.0, 0.1));
        physics.refresh_queries();
        let mut camera = FollowCamera::default();
        for pitch in [-0.9, -0.3, 0.0, 0.4, 0.9] {
            let sitting = CameraSubject { seated: true, pitch, ..subject(Vec3::ZERO) };
            for _ in 0..200 {
                let view = camera.update(&physics, sitting, DT);
                assert!(view.eye.z < 0.9 - 0.05, "through the window: {:?}", view.eye);
                assert!(view.eye.y > SEAT_LOWEST - 0.01, "into the chair: {:?}", view.eye);
            }
        }
        let mut last = camera.update(&physics, CameraSubject { seated: true, ..subject(Vec3::ZERO) }, DT);
        for _ in 0..300 {
            let view = camera.update(&physics, subject(Vec3::new(0.5, 0.0, 0.0)), DT);
            assert!(view.eye.distance(last.eye) < 0.09, "standing up must not jump");
            last = view;
        }
        assert!((last.eye.y - STAND_HEIGHT).abs() < 0.05);
    }

    /// A corridor along Z, 1.6 m wide and 2.7 m high, that opens into a yard at z = 0.
    fn corridor() -> RapierPhysics {
        let mut physics = RapierPhysics::new();
        for x in [-0.9, 0.9] {
            physics.add_static_box(Vec3::new(x, 1.5, -10.0), Vec3::new(0.1, 1.5, 10.0));
        }
        physics.add_static_box(Vec3::new(0.0, 2.8, -10.0), Vec3::new(1.0, 0.1, 10.0));
        physics.add_static_box(Vec3::new(0.0, 1.5, -20.1), Vec3::new(1.0, 1.5, 0.1));
        physics.add_static_box(Vec3::new(0.0, -0.1, 0.0), Vec3::new(30.0, 0.1, 30.0));
        physics.refresh_queries();
        physics
    }

    #[test]
    fn camera_stays_inside_a_corridor_whatever_the_layers_do() {
        let physics = corridor();
        let mut camera = FollowCamera::default();
        let wild = Offset { side: 0.45, up: 0.24, back: 0.75, roll: 3.0, fov: 16.0 };
        for turn in 0..720 {
            let angle = turn as f32 * 0.05;
            let sign = if turn % 2 == 0 { 1.0 } else { -1.0 };
            let offset = Offset { side: wild.side * sign, up: wild.up * sign, ..wild };
            let hero = CameraSubject {
                yaw: angle,
                pitch: 0.9 * (angle * 0.37).sin(),
                offset,
                ..subject(Vec3::new(0.35 * (angle * 0.2).sin(), 0.0, -12.0))
            };
            let eye = camera.update(&physics, hero, DT).eye;
            assert!(eye.x.abs() < 0.78 && eye.y < 2.68 && eye.y > 0.02, "clipped: {eye:?}");
        }
    }

    /// Walks paths through a real level and looks everywhere on the way.
    /// `UC_LEVEL=<level.ron> cargo test -p uc-render --lib real_level -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the path of a level in UC_LEVEL"]
    fn camera_is_never_inside_a_wall_in_a_real_level() {
        let file = std::env::var("UC_LEVEL").expect("UC_LEVEL");
        let spec = uc_world::WorldSpec::load_ron(std::path::Path::new(&file)).unwrap();
        let (_, mut physics, _, _) = uc_world::instantiate_world(&spec, uc_core::WorldId(1));
        physics.refresh_queries();
        let solid = |p: Vec3| {
            spec.static_boxes.iter().filter(|b| b.collidable).find(|b| {
                let d = (p - b.center).abs() - b.half_extents;
                d.max_element() < -0.01
            })
        };
        let paths: [(&str, Vec<Vec3>); 4] = [
            ("stairs", vec![Vec3::new(-35.1, 0.0, 18.4), Vec3::new(-35.1, 0.0, 19.2), Vec3::new(-35.1, 2.9, 23.6)]),
            ("passage", vec![Vec3::new(-36.5, 0.0, 16.0), Vec3::new(-47.5, 0.0, 16.0)]),
            ("lane", vec![Vec3::new(-58.8, 0.0, 26.0), Vec3::new(-58.8, 0.0, -16.0)]),
            ("rooms", spec.zones.iter().map(|z| {
                let middle = (z.bounds_min + z.bounds_max) * 0.5;
                Vec3::new(middle.x, z.bounds_min.y.max(0.0), middle.z)
            }).collect()),
        ];
        for (name, path) in paths {
            let mut camera = FollowCamera::default();
            let (mut frames, mut inside, mut hidden, mut jump, mut arm) = (0, 0, 0, 0.0_f32, 0.0_f32);
            let mut last: Option<(Vec3, Vec3)> = None;
            let mut look = 0.0_f32;
            let mut jumps = 0;
            let legs: Vec<(Vec3, Vec3)> = if name == "rooms" {
                camera.reset();
                path.iter().map(|p| (*p, *p)).collect()
            } else {
                path.windows(2).map(|w| (w[0], w[1])).collect()
            };
            for (from, to) in legs {
                let steps = ((from.distance(to) / 2.2 / DT) as usize).max(500);
                if name == "rooms" {
                    camera.reset();
                    last = None;
                }
                for step in 0..steps {
                    let feet = from.lerp(to, step as f32 / steps as f32);
                    if solid(feet + Vec3::Y * 1.5).is_some() {
                        continue;
                    }
                    look += 0.012;
                    let hero = CameraSubject { yaw: look, pitch: 0.45 * (look * 0.61).sin(), ..subject(feet) };
                    let view = camera.update(&physics, hero, DT);
                    frames += 1;
                    arm += view.eye.distance(feet + Vec3::Y * STAND_HEIGHT);
                    hidden += usize::from(view.inside_player);
                    if let Some(b) = solid(view.eye) {
                        if inside == 0 {
                            println!("  {name}: eye {:?} in {} for feet {feet:?}", view.eye, b.name);
                        }
                        inside += 1;
                    }
                    if let Some((eye, at)) = last {
                        let moved = (view.eye - eye - (feet - at)).length();
                        jump = jump.max(moved);
                        jumps += usize::from(moved > 0.2);
                    }
                    last = Some((view.eye, feet));
                }
            }
            let share = |n: usize| 100.0 * n as f32 / frames.max(1) as f32;
            println!("{name}: {frames} frames, in a wall {:.2} %, body hidden {:.1} %, {jumps} jumps, largest {jump:.3} m, mean distance {:.2} m",
                share(inside), share(hidden), arm / frames.max(1) as f32);
            assert_eq!(inside, 0, "{name}");
        }
    }

    #[test]
    fn layers_never_turn_the_picture() {
        let physics = corridor();
        let mut camera = FollowCamera::default();
        let offset = Offset { side: 0.3, up: -0.2, back: 0.5, roll: 2.0, fov: 9.0 };
        let hero = CameraSubject { yaw: 0.7, pitch: -0.2, offset, ..subject(Vec3::new(0.0, 0.0, 8.0)) };
        let view = camera.update(&physics, hero, DT);
        let plain = FollowCamera::default()
            .update(&physics, CameraSubject { offset: Offset::default(), ..hero }, DT);
        let look = |v: &CameraView| (v.target - v.eye).normalize();
        assert!(look(&view).distance(look(&plain)) < 1e-5);
        assert!(view.up().dot(look(&view)).abs() < 1e-5 && view.up().y > 0.99 * 0.98);
    }

    #[test]
    fn walking_from_a_corridor_into_the_open_never_jumps() {
        let physics = corridor();
        let mut camera = FollowCamera::default();
        let at = |z: f32| CameraSubject { yaw: std::f32::consts::PI, ..subject(Vec3::new(0.0, 0.0, z)) };
        let mut last = camera.update(&physics, at(-9.0), DT);
        assert!(camera.surroundings().indoors > 0.9 && camera.surroundings().tight > 0.9);
        assert!(last.eye.distance(Vec3::new(0.0, STAND_HEIGHT, -9.0)) < 2.0, "closer inside");
        let mut z = -9.0;
        while z < 9.0 {
            z += 3.8 * DT;
            let view = camera.update(&physics, at(z), DT);
            assert!(view.eye.distance(last.eye) < 0.09, "popped at z = {z}: {:?}", view.eye);
            last = view;
        }
        assert!(camera.surroundings().indoors < 0.1);
        assert!(z - last.eye.z > 2.6, "farther away outside");
    }

    #[test]
    fn shoulder_never_reaches_through_a_side_wall() {
        let mut physics = RapierPhysics::new();
        // Wall face 0.4 m to the right of the player.
        physics.add_static_box(Vec3::new(0.9, 2.0, 0.0), Vec3::new(0.5, 2.0, 8.0));
        physics.refresh_queries();
        let mut camera = FollowCamera::default();
        let view = camera.update(&physics, subject(Vec3::ZERO), DT);
        assert!(view.eye.x < 0.4 - 0.05, "{:?}", view.eye);
    }
}
