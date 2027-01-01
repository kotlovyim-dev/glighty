//! Everything that makes the camera feel held by somebody: sprinting, blows, doors, dread.
//!
//! Each layer is a critically damped spring that adds a small offset to the follow camera. Layers
//! move the lens, roll it and change its angle of view. They never turn it, so the picture always
//! points exactly where the mouse does. Visual only: nothing here reaches the simulation.

use std::f32::consts::{E, TAU};

use uc_core::{Vec3, VisualEvent, VisualEventKind};
use uc_physics::{SPRINT_SPEED, WALK_SPEED};

/// A shift of the lens, seen from the camera: metres, then degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Offset {
    /// To the right.
    pub(crate) side: f32,
    pub(crate) up: f32,
    /// Away from what the camera looks at.
    pub(crate) back: f32,
    /// Clockwise tilt.
    pub(crate) roll: f32,
    /// Widens the angle of view.
    pub(crate) fov: f32,
}

const fn by(side: f32, up: f32, back: f32, roll: f32, fov: f32) -> Offset {
    Offset { side, up, back, roll, fov }
}

impl Offset {
    fn add(&mut self, other: Offset, part: f32) {
        self.side += other.side * part;
        self.up += other.up * part;
        self.back += other.back * part;
        self.roll += other.roll * part;
        self.fov += other.fov * part;
    }

    fn scaled(mut self, by: f32) -> Offset {
        let whole = std::mem::take(&mut self);
        self.add(whole, by);
        self
    }

    fn limited(self) -> Offset {
        let within = |v: f32, limit: f32| v.clamp(-limit, limit);
        Offset {
            side: within(self.side, LIMITS.side),
            up: within(self.up, LIMITS.up),
            back: within(self.back, LIMITS.back),
            roll: within(self.roll, LIMITS.roll),
            fov: within(self.fov, LIMITS.fov),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Every amount in one place
// ---------------------------------------------------------------------------------------------

/// No sum of layers ever goes beyond this, in either direction.
pub(crate) const LIMITS: Offset = by(0.45, 0.24, 0.75, 3.0, 16.0);

/// A layer that lasts as long as something is true. Rates are in 1/s: higher is quicker.
struct Hold {
    at_full: Offset,
    rate_in: f32,
    rate_out: f32,
}

const fn hold(at_full: Offset, rate_in: f32, rate_out: f32) -> Hold {
    Hold { at_full, rate_in, rate_out }
}

const SPRINT: usize = 0;
/// Hunted: more room behind and beside the hero, to see what follows round a corner.
const HUNTED: usize = 1;
const CROUCH: usize = 2;
/// Sneaking close to a monster: the picture creeps in.
const CREEP: usize = 3;
const OBSERVE: usize = 4;
const HOLDS: [Hold; 5] = [
    hold(by(0.14, -0.12, 0.42, 0.0, 9.0), 11.0, 4.0),
    hold(by(0.10, 0.05, 0.20, 0.0, 2.0), 3.0, 1.6),
    hold(by(0.0, -0.03, -0.45, 0.0, -3.0), 8.0, 7.0),
    hold(by(-0.08, 0.0, -0.40, 0.0, -4.0), 1.1, 2.2),
    hold(by(-0.10, 0.0, -0.40, 0.0, -13.0), 2.6, 5.0),
];

/// A push that is felt and then lets go. It peaks at its amount after `1 / rate` seconds.
struct Kick {
    peak: Offset,
    rate: f32,
    /// Part of the shaking that "less flashing and shake" halves.
    shakes: bool,
}

const fn kick(peak: Offset, rate: f32, shakes: bool) -> Kick {
    Kick { peak, rate, shakes }
}

const SWING: usize = 0;
const HIT: usize = 1;
const KILL: usize = 2;
const HURT: usize = 3;
const THROW: usize = 4;
const REACH: usize = 5;
const RECOIL: usize = 6;
const WARM: usize = 7;
const DOOR: usize = 8;
const SLAM: usize = 9;
const DREAD: usize = 10;
const FOOTFALL: usize = 11;
const LAND: usize = 12;
const START: usize = 13;
const STOP: usize = 14;
const KICKS: [Kick; 15] = [
    // Strike: lean into the swing, a jolt on contact, and a slow push in when it kills.
    kick(by(0.04, -0.02, -0.14, -0.8, -1.5), 13.0, false),
    kick(by(-0.03, 0.02, 0.09, 1.3, 2.0), 24.0, true),
    kick(by(-0.05, 0.0, -0.26, 0.0, -5.0), 5.0, false),
    kick(by(0.0, -0.05, 0.0, 2.4, 3.0), 15.0, true),
    // A thrown bell is followed for a moment, as the eye would.
    kick(by(0.12, 0.08, -0.22, 0.7, -4.0), 4.0, false),
    kick(by(-0.05, -0.08, -0.26, 0.0, -2.5), 4.5, false),
    // Fire: thrown back, then drawn towards the warmth.
    kick(by(0.0, 0.04, 0.30, 0.0, 5.0), 11.0, true),
    kick(by(0.0, 0.0, -0.22, 0.0, -3.0), 1.8, false),
    // Shoulder first through a door, and the jolt of one slammed shut.
    kick(by(-0.20, -0.04, -0.34, -1.4, 3.0), 4.0, false),
    kick(by(0.0, 0.07, 0.08, 1.5, 1.5), 22.0, true),
    kick(by(0.0, 0.0, -0.22, 0.0, -7.0), 3.4, false),
    kick(by(0.0, -0.05, 0.0, 0.5, 0.0), 19.0, true),
    kick(by(0.0, -0.13, 0.0, 0.0, 1.0), 13.0, true),
    // The first stride of a sprint leaves the camera behind; stopping lets it catch up.
    kick(by(0.0, -0.03, 0.12, 0.0, 2.0), 9.0, false),
    kick(by(0.0, -0.05, -0.16, 0.0, -2.0), 5.5, false),
];

/// How far a blow moves the lens away from whoever struck it.
const KNOCK_M: f32 = 0.20;
const KNOCK_RATE: f32 = 12.0;

/// Step bob at a crouch, a walk and a sprint: sideways and upwards in metres, roll in degrees.
const BOB: [[f32; 3]; 3] = [[0.004, 0.006, 0.04], [0.009, 0.013, 0.10], [0.030, 0.042, 0.42]];
/// Metres covered by two steps: `a + b * speed`. The hero's walk uses the same numbers.
/// How fast the camera's steps fall in with the legs, per second.
const STRIDE_MATCH: f32 = 14.0;
const STRIDE: [f32; 2] = [0.55, 0.46];
/// Lean into a turn: degrees at a quick turn (radians per second) in a full sprint.
const LEAN: f32 = 1.7;
const LEAN_FULL_TURN: f32 = 3.0;
/// Out of breath after a sprint: metres, degrees of view, breaths per second.
const BREATH: [f32; 3] = [0.022, 0.5, 0.55];
/// Badly hurt or infected: slow swaying, in metres and degrees.
const ILL: [f32; 2] = [0.035, 1.0];

// ---------------------------------------------------------------------------------------------

/// Critically damped spring: comes back as fast as it can without swinging past its goal.
/// The step is exact, so it is stable at any frame rate.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Spring {
    x: f32,
    v: f32,
}

impl Spring {
    fn step(&mut self, goal: f32, rate: f32, dt: f32) -> f32 {
        let gap = self.x - goal;
        let pull = (self.v + rate * gap) * dt;
        let decay = (-rate * dt).exp();
        self.x = goal + (gap + pull) * decay;
        self.v = (self.v - rate * pull) * decay;
        self.x
    }

    /// Moves `from` towards `goal`, keeping the speed it already has.
    pub(crate) fn glide(&mut self, from: f32, goal: f32, rate: f32, dt: f32) -> f32 {
        self.x = from;
        self.step(goal, rate, dt)
    }

    /// Starts a push that will peak at `amount`.
    fn push(&mut self, amount: f32, rate: f32) {
        self.v += amount * rate * E;
    }
}

/// What the layers need to know about this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Motion {
    /// Where the legs are in a whole stride of two steps, if the body is on screen.
    pub(crate) stride: Option<f32>,
    pub(crate) velocity: Vec3,
    pub(crate) yaw: f32,
    pub(crate) sprinting: bool,
    pub(crate) crouching: bool,
    pub(crate) observing: bool,
    /// Something is chasing the player.
    pub(crate) hunted: bool,
    /// Metres to the nearest living monster.
    pub(crate) nearest: f32,
    pub(crate) stamina: f32,
    pub(crate) health: f32,
    pub(crate) contagion: f32,
    /// The player's own setting, 0 to 1.
    pub(crate) strength: f32,
    pub(crate) reduced_flash: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            stride: None,
            velocity: Vec3::ZERO,
            yaw: 0.0,
            sprinting: false,
            crouching: false,
            observing: false,
            hunted: false,
            nearest: f32::INFINITY,
            stamina: 1.0,
            health: 1.0,
            contagion: 0.0,
            strength: 1.0,
            reduced_flash: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CameraLayers {
    holds: [Spring; HOLDS.len()],
    kicks: [Spring; KICKS.len()],
    /// World direction a blow throws the lens in.
    knock: [Spring; 2],
    /// Strength of the step bob at the three gaits.
    bob: [Spring; 3],
    lean: Spring,
    breath: Spring,
    ill: Spring,
    /// Part of a left-right pair of steps, 0 to 1.
    stride: f32,
    clock: f32,
    was_sprinting: bool,
    last_yaw: Option<f32>,
    falling: f32,
    /// Which way the next heavy footfall tilts the picture.
    side: f32,
}

impl CameraLayers {
    fn kick(&mut self, which: usize, amount: f32) {
        self.kicks[which].push(amount.clamp(-1.0, 1.0), KICKS[which].rate);
    }

    /// Something happened in the simulation. `player` is where the hero stands.
    pub(crate) fn event(&mut self, event: &VisualEvent, player: Vec3, yaw: f32) {
        let s = event.strength.clamp(0.0, 1.0);
        let near = 1.0 - (event.position.distance(player) / 14.0).clamp(0.0, 1.0);
        match event.kind {
            VisualEventKind::StrikeSwing => self.kick(SWING, 0.6 + 0.4 * s),
            VisualEventKind::StrikeHit => self.kick(HIT, 0.5 + 0.5 * s),
            VisualEventKind::Kill => self.kick(KILL, near.max(0.3)),
            VisualEventKind::PlayerHurt { from } => {
                let away = (player - from) * Vec3::new(1.0, 0.0, 1.0);
                let away = away.normalize_or_zero();
                let force = 0.45 + 0.55 * s;
                self.knock[0].push(away.x * force, KNOCK_RATE);
                self.knock[1].push(away.z * force, KNOCK_RATE);
                // The head goes the same way as the lens.
                let to_right = away.dot(Vec3::new(yaw.cos(), 0.0, -yaw.sin()));
                let tilt = if to_right < 0.0 { -force } else { force };
                self.kick(HURT, tilt);
            }
            VisualEventKind::BellThrown => self.kick(THROW, 1.0),
            VisualEventKind::PickUp | VisualEventKind::Pour | VisualEventKind::TurnKey | VisualEventKind::HelpUp => {
                self.kick(REACH, 1.0)
            }
            VisualEventKind::PushHeavy => self.kick(DOOR, 1.0),
            VisualEventKind::Thank => {}
            VisualEventKind::Ignite => {
                self.kick(RECOIL, s * near);
                self.kick(WARM, s * near);
            }
            VisualEventKind::DoorOpened => self.kick(DOOR, if near > 0.75 { 1.0 } else { 0.0 }),
            VisualEventKind::DoorSlam | VisualEventKind::DoorSmashed => {
                self.kick(SLAM, (0.4 + 0.6 * s) * near);
            }
            VisualEventKind::MonsterNoticed => self.kick(DREAD, 0.5 + 0.5 * s),
            VisualEventKind::StalkerStep => {
                self.side = if self.side > 0.0 { -1.0 } else { 1.0 };
                self.kick(FOOTFALL, self.side * s);
            }
        }
    }

    /// 0 at rest, 1 in a full sprint. Drives the ink strokes and the wind.
    pub(crate) fn rush(&self) -> f32 {
        self.holds[SPRINT].x.clamp(0.0, 1.0)
    }

    /// Part of the left-right pair of steps the hero is in.
    #[cfg(test)]
    fn stride(&self) -> f32 {
        self.stride
    }

    pub(crate) fn update(&mut self, m: &Motion, dt: f32) -> Offset {
        if dt > 0.0 {
            self.advance(m, dt);
        }
        self.sum(m)
    }

    fn advance(&mut self, m: &Motion, dt: f32) {
        self.clock += dt;
        let speed = m.velocity.x.hypot(m.velocity.z);
        let sprinting = m.sprinting && speed > WALK_SPEED * 0.8;
        if sprinting != self.was_sprinting {
            self.kick(if sprinting { START } else { STOP }, 1.0);
            self.was_sprinting = sprinting;
        }

        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let close = 1.0 - ((m.nearest - 2.0) / 8.0).clamp(0.0, 1.0);
        // Follows the real speed, so a wall or an empty breath ends the rush at once.
        let slow = WALK_SPEED * 0.7;
        let full = ((speed - slow) / (SPRINT_SPEED - slow)).clamp(0.0, 1.0);
        let mut goals = [0.0; HOLDS.len()];
        goals[SPRINT] = flag(sprinting) * full;
        goals[HUNTED] = flag(m.hunted);
        goals[CROUCH] = flag(m.crouching);
        goals[CREEP] = flag(m.crouching && !m.hunted) * close;
        goals[OBSERVE] = flag(m.observing);
        for ((spring, goal), hold) in self.holds.iter_mut().zip(goals).zip(&HOLDS) {
            let rate = if goal > spring.x { hold.rate_in } else { hold.rate_out };
            spring.step(goal, rate, dt);
        }
        for (spring, kick) in self.kicks.iter_mut().zip(&KICKS) {
            spring.step(0.0, kick.rate, dt);
        }
        for spring in &mut self.knock {
            spring.step(0.0, KNOCK_RATE, dt);
        }

        // Steps follow the distance actually covered, never a clock.
        self.stride = (self.stride + speed * dt / (STRIDE[0] + STRIDE[1] * speed)).fract();
        if let Some(legs) = m.stride {
            // Drift towards the real steps by the shorter way round.
            let off = (legs - self.stride + 0.5).rem_euclid(1.0) - 0.5;
            self.stride = (self.stride + off * (1.0 - (-STRIDE_MATCH * dt).exp())).rem_euclid(1.0);
        }
        let moving = (speed / 1.2).clamp(0.0, 1.0);
        let run = ((speed - WALK_SPEED) / (SPRINT_SPEED - WALK_SPEED)).clamp(0.0, 1.0);
        let gaits = if m.crouching {
            [moving, 0.0, 0.0]
        } else {
            [0.0, moving * (1.0 - run), moving * run]
        };
        for (spring, goal) in self.bob.iter_mut().zip(gaits) {
            spring.step(goal, 9.0, dt);
        }

        let turned = self.last_yaw.map_or(0.0, |last| {
            let d = m.yaw - last;
            d - (d / TAU).round() * TAU
        });
        self.last_yaw = Some(m.yaw);
        let turning = (turned / dt / LEAN_FULL_TURN).clamp(-1.0, 1.0);
        let pace = (speed / SPRINT_SPEED).clamp(0.0, 1.0).powi(2);
        self.lean.step(-turning * pace, 7.0, dt);

        // Breathing shows once the running stops, and more the emptier the lungs are.
        let winded = (1.0 - m.stamina).clamp(0.0, 1.0) * if sprinting { 0.25 } else { 1.0 };
        self.breath.step(winded, if winded > self.breath.x { 3.0 } else { 1.2 }, dt);
        let weak = ((0.35 - m.health) / 0.35).clamp(0.0, 1.0);
        self.ill.step(weak.max(m.contagion.clamp(0.0, 1.0) * 0.8), 1.5, dt);

        let fall = (-m.velocity.y).max(0.0);
        if fall < 0.5 && self.falling > 2.5 {
            self.kick(LAND, (self.falling - 2.0) / 7.0);
        }
        self.falling = if fall < 0.5 { 0.0 } else { fall };
    }

    fn sum(&self, m: &Motion) -> Offset {
        let strength = m.strength.clamp(0.0, 1.0);
        if strength <= 0.0 {
            return Offset::default();
        }
        let mut out = Offset::default();
        for (spring, hold) in self.holds.iter().zip(&HOLDS) {
            out.add(hold.at_full, spring.x);
        }
        let shake = if m.reduced_flash { 0.5 } else { 1.0 };
        for (i, (spring, kick)) in self.kicks.iter().zip(&KICKS).enumerate() {
            let part = spring.x * if kick.shakes { shake } else { 1.0 };
            out.add(kick.peak, part);
            if matches!(i, HURT | FOOTFALL) {
                // The sign only says which way to tilt; the drop and the view do not turn round.
                let wrong = part - part.abs();
                out.up -= kick.peak.up * wrong;
                out.fov -= kick.peak.fov * wrong;
            }
        }
        let (sin, cos) = m.yaw.sin_cos();
        let knock = Vec3::new(self.knock[0].x, 0.0, self.knock[1].x) * KNOCK_M * shake;
        out.side += knock.x * cos - knock.z * sin;
        out.back += knock.x * sin + knock.z * cos;

        let (step, double) = ((TAU * self.stride).sin(), (TAU * 2.0 * self.stride).cos());
        for (spring, [side, up, roll]) in self.bob.iter().zip(BOB) {
            out.side += side * step * spring.x;
            out.up += up * double * spring.x;
            out.roll += roll * step * spring.x;
        }
        out.roll += LEAN * self.lean.x;

        let breath = (TAU * BREATH[2] * self.clock).sin() * self.breath.x;
        out.up += BREATH[0] * breath;
        out.fov += BREATH[1] * breath;
        let t = self.clock;
        out.side += ILL[0] * self.ill.x * (t * 0.9).sin();
        out.roll += ILL[1] * self.ill.x * ((t * 0.7).sin() * 0.7 + (t * 1.3).sin() * 0.3);
        out.limited().scaled(strength)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 144.0;

    fn event(kind: VisualEventKind) -> VisualEvent {
        VisualEvent { seq: 1, kind, position: Vec3::ZERO, strength: 1.0 }
    }

    fn all_events() -> Vec<VisualEvent> {
        [
            VisualEventKind::StrikeSwing,
            VisualEventKind::StrikeHit,
            VisualEventKind::Kill,
            VisualEventKind::PlayerHurt { from: Vec3::X },
            VisualEventKind::BellThrown,
            VisualEventKind::PickUp,
            VisualEventKind::Pour,
            VisualEventKind::Ignite,
            VisualEventKind::DoorOpened,
            VisualEventKind::DoorSlam,
            VisualEventKind::DoorSmashed,
            VisualEventKind::MonsterNoticed,
            VisualEventKind::StalkerStep,
        ]
        .map(event)
        .to_vec()
    }

    fn sprint() -> Motion {
        Motion {
            velocity: Vec3::new(0.0, 0.0, -SPRINT_SPEED),
            sprinting: true,
            ..Motion::default()
        }
    }

    fn size(o: Offset) -> f32 {
        o.side.abs() + o.up.abs() + o.back.abs() + o.roll.abs() * 0.1 + o.fov.abs() * 0.05
    }

    fn assert_within(o: Offset) {
        for (v, limit) in [
            (o.side, LIMITS.side),
            (o.up, LIMITS.up),
            (o.back, LIMITS.back),
            (o.roll, LIMITS.roll),
            (o.fov, LIMITS.fov),
        ] {
            assert!(v.is_finite() && v.abs() <= limit + 1e-5, "{o:?}");
        }
    }

    #[test]
    fn every_kick_is_felt_and_returns_to_zero() {
        for e in all_events() {
            let mut layers = CameraLayers::default();
            layers.event(&e, Vec3::ZERO, 0.3);
            let felt = (0..40).map(|_| size(layers.update(&Motion::default(), DT))).fold(0.0, f32::max);
            assert!(felt > 0.04, "{:?} cannot be felt: {felt}", e.kind);
            for _ in 0..(144 * 8) {
                layers.update(&Motion::default(), DT);
            }
            let rest = size(layers.update(&Motion::default(), DT));
            assert!(rest < 1e-3, "{:?} leaves {rest}", e.kind);
        }
    }

    #[test]
    fn everything_at_once_stays_within_the_limits_at_any_frame_rate() {
        for dt in [1.0 / 1000.0, 1.0 / 60.0, 0.1] {
            let mut layers = CameraLayers::default();
            let mut m = Motion { hunted: true, nearest: 1.0, stamina: 0.0, health: 0.05, contagion: 1.0, ..sprint() };
            for i in 0..600 {
                for e in all_events() {
                    layers.event(&e, Vec3::ZERO, m.yaw);
                }
                m.yaw += 0.4;
                m.observing = i % 50 > 25;
                assert_within(layers.update(&m, dt));
            }
        }
    }

    #[test]
    fn sprint_widens_quickly_and_settles_slowly() {
        let mut layers = CameraLayers::default();
        let fov_after = |layers: &mut CameraLayers, m: Motion, secs: f32| {
            let mut out = Offset::default();
            for _ in 0..(secs / DT) as usize {
                out = layers.update(&m, DT);
            }
            out.fov
        };
        let early = fov_after(&mut layers, sprint(), 0.3);
        let full = fov_after(&mut layers, sprint(), 2.0);
        assert!((8.0..=10.0).contains(&full), "{full}");
        assert!(early > full * 0.8, "{early}");
        assert!(layers.rush() > 0.95);
        let letting_go = fov_after(&mut layers, Motion::default(), 0.3);
        assert!(letting_go > full * 0.25 && letting_go < full, "{letting_go}");
        assert!(fov_after(&mut layers, Motion::default(), 5.0).abs() < 0.01);
    }

    #[test]
    fn steps_follow_the_ground_covered() {
        let mut fine = CameraLayers::default();
        let mut coarse = CameraLayers::default();
        let m = Motion { velocity: Vec3::new(2.0, 0.0, 0.0), ..Motion::default() };
        for _ in 0..240 {
            fine.update(&m, 1.0 / 240.0);
        }
        for _ in 0..30 {
            coarse.update(&m, 1.0 / 30.0);
        }
        assert!((fine.stride() - coarse.stride()).abs() < 1e-3);
        let before = fine.stride();
        fine.update(&Motion::default(), 1.0);
        assert_eq!(fine.stride(), before, "nobody steps while standing still");
    }

    #[test]
    fn a_blow_throws_the_lens_away_from_the_attacker() {
        for (yaw, from, check) in [
            (0.0, Vec3::new(3.0, 0.0, 0.0), (-1.0, 0.0)),
            (0.0, Vec3::new(0.0, 0.0, -3.0), (0.0, 1.0)),
            // Facing -X, an attacker at -X is in front, so the lens goes back.
            (std::f32::consts::FRAC_PI_2, Vec3::new(-3.0, 0.0, 0.0), (0.0, 1.0)),
        ] {
            let mut layers = CameraLayers::default();
            layers.event(&event(VisualEventKind::PlayerHurt { from }), Vec3::ZERO, yaw);
            let m = Motion { yaw, ..Motion::default() };
            let mut out = Offset::default();
            for _ in 0..10 {
                out = layers.update(&m, DT);
            }
            assert!(out.side * check.0 + out.back * check.1 > 0.08, "{out:?}");
        }
    }

    #[test]
    fn the_setting_switches_it_all_off_and_less_shake_halves_the_jolts() {
        let peak = |strength: f32, reduced_flash: bool| {
            let mut layers = CameraLayers::default();
            layers.event(&event(VisualEventKind::DoorSlam), Vec3::ZERO, 0.0);
            let m = Motion { strength, reduced_flash, ..Motion::default() };
            (0..30).map(|_| layers.update(&m, DT).up).fold(0.0, f32::max)
        };
        assert_eq!(peak(0.0, false), 0.0);
        assert!((peak(0.5, false) * 2.0 - peak(1.0, false)).abs() < 1e-4);
        assert!((peak(1.0, true) * 2.0 - peak(1.0, false)).abs() < 1e-4);
    }
}
