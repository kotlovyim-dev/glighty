//! The guided opening of a level as data: steps, what to do in each, and cinematic shots.
//! The simulation (`uc-sim`) plays it.

use serde::{Deserialize, Serialize};
use uc_core::{Quat, Vec3};
use uc_ecs::Transform3D;

/// One step. Its scene plays first, then its tasks are done one after another.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StoryStep {
    pub id: String,
    #[serde(default)]
    pub scene: Vec<SceneShot>,
    #[serde(default)]
    pub tasks: Vec<StoryTask>,
    /// Marker where a retry of this step begins.
    #[serde(default)]
    pub place: Option<String>,
    /// Walking into this area ends the step, whatever is left undone.
    #[serde(default)]
    pub leave: Option<String>,
}

/// One camera move. The camera eases along `eye` while looking along `target`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SceneShot {
    pub seconds: f32,
    pub eye: Vec<Vec3>,
    pub target: Vec<Vec3>,
    /// Field of view at the start and at the end, in degrees.
    pub fov: (f32, f32),
    #[serde(default)]
    pub say: Option<String>,
}

/// One thing to do, with its tutorial card (`tutorial.<id>.title` and `.body`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StoryTask {
    pub id: String,
    pub goal_key: String,
    #[serde(default)]
    pub goal: Option<GoalPoint>,
    /// Locale keys of the key caps drawn on the card. Empty: no card.
    #[serde(default)]
    pub keys: Vec<String>,
    pub done: TaskDone,
    /// Marker where a retry begins once this task has started.
    #[serde(default)]
    pub place: Option<String>,
    /// Spoken after 45 s and after 90 s without progress.
    #[serde(default)]
    pub hints: Vec<String>,
    /// Time slows down until the player acts.
    #[serde(default)]
    pub slow: bool,
    /// A line somebody says as the task begins.
    #[serde(default)]
    pub say: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum GoalPoint {
    Marker(String),
    Person(String),
    Monster(String),
    Fixture(String),
}

/// What completes a task.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum TaskDone {
    /// Turn the view this far in total, in radians.
    Look(f32),
    /// All of these facts hold. Items are facts too (`item_fuse`), and so is having talked to
    /// somebody (`met_<name>`) or having looked at something (`saw_<name>`).
    Facts(Vec<String>),
    /// At least this many of the facts have ever been true.
    Count(u32, Vec<String>),
    /// Study the monster of this name for a moment.
    Observe(String),
    /// The monster of this name is dead.
    Kill(String),
    Reach(String),
    /// Crouch in cover for this many seconds.
    Hide(f32),
    LanternOut,
    ThrowBell,
    /// The whole pack is dead, or this many seconds have passed.
    PackBurned(f32),
}

/// Something the player uses with E: a cup, a fuse box, a crate to shove against a door.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FixtureSpec {
    pub name: String,
    pub position: Vec3,
    pub radius: f32,
    /// Locale key of the prompt.
    pub prompt: String,
    /// Facts that must hold for the fixture to be there at all; `!fact` means it must not.
    #[serde(default)]
    pub when: Vec<String>,
    /// Items and facts needed to use it.
    #[serde(default)]
    pub needs: Vec<String>,
    /// What the player reads when something is missing.
    #[serde(default)]
    pub missing: Option<String>,
    /// Facts taken away by using it.
    #[serde(default)]
    pub spends: Vec<String>,
    /// Facts set by using it.
    #[serde(default)]
    pub gives: Vec<String>,
    /// What the player reads after using it.
    #[serde(default)]
    pub text: Option<String>,
    /// Box that disappears, because the player took it.
    #[serde(default)]
    pub takes: Option<String>,
    /// Box that slides to a new centre and becomes solid there.
    #[serde(default)]
    pub moves: Option<(String, Vec3)>,
    /// Door that is unlocked and opened.
    #[serde(default)]
    pub opens: Option<String>,
    /// Power line that gets the current. The other lines of its group go dark.
    #[serde(default)]
    pub power: Option<String>,
    /// Can be used again and again.
    #[serde(default)]
    pub repeat: bool,
    /// Heavy: E has to be pressed this many more times before it gives way.
    #[serde(default)]
    pub heavy: u32,
}

impl FixtureSpec {
    pub fn used_fact(&self) -> String {
        format!("used_{}", self.name)
    }
}

/// Lamps and machines on one fuse.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PowerLine {
    pub name: String,
    /// One line of a group has power at a time.
    pub group: String,
    pub on: bool,
    pub lights: Vec<String>,
}

/// A floor above the ground, or a flight of stairs up to it. The ground below it is solid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StoreySpec {
    /// West and north edge.
    pub min: (f32, f32),
    /// East and south edge.
    pub max: (f32, f32),
    /// Height at the north edge and at the south edge.
    pub height: (f32, f32),
}

impl StoreySpec {
    pub fn contains(&self, pos: Vec3) -> bool {
        (self.min.0..=self.max.0).contains(&pos.x) && (self.min.1..=self.max.1).contains(&pos.z)
    }

    pub fn floor_at(&self, z: f32) -> f32 {
        let t = ((z - self.min.1) / (self.max.1 - self.min.1)).clamp(0.0, 1.0);
        self.height.0 + (self.height.1 - self.height.0) * t
    }

    /// Centre, half size and turn around the x axis of the slab people walk on.
    pub fn slab(&self) -> (Vec3, Vec3, f32) {
        const THICK: f32 = 0.2;
        let (rise, run) = (self.height.1 - self.height.0, self.max.1 - self.min.1);
        let slope = rise.atan2(run);
        let center = Vec3::new(
            (self.min.0 + self.max.0) / 2.0,
            (self.height.0 + self.height.1) / 2.0,
            (self.min.1 + self.max.1) / 2.0,
        ) - Vec3::new(0.0, slope.cos(), -slope.sin()) * THICK;
        let half = Vec3::new(
            (self.max.0 - self.min.0) / 2.0,
            THICK,
            rise.hypot(run) / 2.0,
        );
        (center, half, -slope)
    }
}

/// A hinged door along one of the map axes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DoorSpec {
    /// Starts with `door_`.
    pub name: String,
    /// On the floor, in the middle of the door's thickness.
    pub hinge: Vec3,
    /// Length from the hinge. Negative: to the west, or to the north.
    pub width: f32,
    pub height: f32,
    /// Closed, it runs west-east; otherwise north-south.
    pub along_x: bool,
    /// Turn from closed to open, in radians.
    pub swing: f32,
    #[serde(default)]
    pub open: bool,
    /// Never opens by hand; this is what the player reads instead.
    #[serde(default)]
    pub locked: Option<String>,
    /// Slams shut and jams once the player walks into this area.
    #[serde(default)]
    pub slams_in: Option<String>,
    /// A Stalker can break it.
    #[serde(default)]
    pub breakable: bool,
}

impl DoorSpec {
    /// Centre and half size of the closed door.
    pub fn closed_box(&self) -> (Vec3, Vec3) {
        let along = if self.along_x { Vec3::X } else { Vec3::Z };
        let across = if self.along_x { Vec3::Z } else { Vec3::X };
        let center = self.hinge + along * (self.width / 2.0) + Vec3::Y * (self.height / 2.0);
        let half = along * (self.width.abs() / 2.0) + Vec3::Y * (self.height / 2.0) + across * 0.06;
        (center, half)
    }

    /// Where the leaf is when it is opened this far, from 0 to 1.
    pub fn leaf(&self, opened: f32) -> Transform3D {
        let closed = if self.along_x {
            0.0
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        let rotation = Quat::from_rotation_y(closed + self.swing * opened);
        let arm = rotation * Vec3::new(self.width / 2.0, 0.0, 0.0);
        Transform3D {
            position: self.hinge + arm + Vec3::Y * (self.height / 2.0),
            rotation,
            scale: Vec3::ONE,
        }
    }
}
