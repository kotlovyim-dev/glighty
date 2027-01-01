//! Hinged doors: opened by hand, slammed by the story, broken by a Stalker.

use uc_audio::AudioSink;
use uc_core::{AudioCue, EntityId, FIXED_DT, Vec3, VisualEventKind};
use uc_ai::SoundEvent;
use uc_physics::PhysicsBackend;

use crate::{Stage1Session, flat_distance};

pub const DOOR_REACH_M: f32 = 1.7;
const OPEN_S: f32 = 0.38;
const SLAM_S: f32 = 0.14;
const BLOWS_TO_BREAK: u32 = 3;
const BLOW_EVERY_S: f32 = 0.55;

/// State of one door of `WorldSpec::doors`, in the same order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Door {
    pub entity: EntityId,
    /// 0 = shut, 1 = open.
    pub opened: f32,
    pub wants_open: bool,
    /// Shut for good.
    pub jammed: bool,
    pub broken: bool,
    pub unlocked: bool,
    blows: u32,
    blow_timer: f32,
}

impl Door {
    pub(crate) fn new(entity: EntityId, open: bool) -> Self {
        Self {
            entity,
            opened: if open { 1.0 } else { 0.0 },
            wants_open: open,
            jammed: false,
            broken: false,
            unlocked: false,
            blows: 0,
            blow_timer: 0.0,
        }
    }

    pub(crate) fn hash_into(&self, mut mix: impl FnMut(u64)) {
        mix(u64::from(self.opened.to_bits()) << 32 | u64::from(self.blow_timer.to_bits()));
        mix(u64::from(self.wants_open)
            | u64::from(self.jammed) << 1
            | u64::from(self.broken) << 2
            | u64::from(self.unlocked) << 3
            | u64::from(self.blows) << 8);
    }
}

impl Stage1Session {
    fn door_index(&self, name: &str) -> Option<usize> {
        self.spec.doors.iter().position(|d| d.name == name)
    }

    /// The shut door the player could put a hand on.
    pub(crate) fn door_in_reach(&self, player: Vec3) -> Option<usize> {
        (self.doors.iter().enumerate())
            .filter(|(_, d)| !d.wants_open && !d.broken)
            .map(|(i, _)| (i, flat_distance(self.spec.doors[i].closed_box().0, player)))
            .filter(|(_, dist)| *dist <= DOOR_REACH_M)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Undoes the lock of a door and pushes it open.
    pub fn unlock_door(&mut self, name: &str, audio: &mut impl AudioSink) {
        if let Some(i) = self.door_index(name) {
            self.doors[i].unlocked = true;
            self.doors[i].jammed = false;
            self.set_door(i, true, audio);
        }
    }

    /// A hand on the door. Locked and jammed ones only rattle.
    pub(crate) fn use_door(&mut self, i: usize, audio: &mut impl AudioSink) {
        let at = self.spec.doors[i].closed_box().0;
        let locked = self.spec.doors[i].locked.clone();
        let locked = locked.filter(|_| !self.doors[i].unlocked);
        let locked = locked.or(self.doors[i].jammed.then(|| "toast.door_jammed".into()));
        if let Some(text) = locked {
            self.toast(&text);
            audio.play_3d(AudioCue::PlayerStrike, at, 0.3, 0.05);
            return;
        }
        self.set_door(i, true, audio);
    }

    pub fn set_door_open(&mut self, name: &str, open: bool, audio: &mut impl AudioSink) {
        if let Some(i) = self.door_index(name) {
            self.set_door(i, open, audio);
        }
    }

    fn set_door(&mut self, i: usize, open: bool, audio: &mut impl AudioSink) {
        if self.doors[i].broken || self.doors[i].wants_open == open {
            return;
        }
        self.doors[i].wants_open = open;
        let door = self.spec.doors[i].clone();
        let (center, half) = door.closed_box();
        if open {
            self.physics.remove_collider(&door.name);
            self.nav.remove_obstacle(&door.name);
        } else {
            self.physics.add_removable_box(&door.name, center, half);
            let (min, max) = (center - half, center + half);
            self.nav
                .add_obstacle_aabb(&door.name, min, max, door.breakable);
        }
        self.nav.process_dirty_tiles(usize::MAX);
        self.physics.refresh_queries();
        let (kind, cue, strength) = if open {
            (VisualEventKind::DoorOpened, AudioCue::DoorOpen, 0.5)
        } else {
            (VisualEventKind::DoorSlam, AudioCue::DoorSlam, 0.8)
        };
        audio.play_3d(cue, center, strength, 0.05);
        self.visual_event(kind, center, strength);
    }

    /// Shuts a door for good.
    pub fn jam_door(&mut self, name: &str, audio: &mut impl AudioSink) {
        if let Some(i) = self.door_index(name) {
            self.set_door(i, false, audio);
            self.doors[i].jammed = !self.doors[i].broken;
        }
    }

    /// One blow against a door. Returns whether `name` was a door at all.
    pub(crate) fn batter_door(&mut self, name: &str, audio: &mut impl AudioSink) -> bool {
        let Some(i) = self.door_index(name) else {
            return false;
        };
        if self.doors[i].broken || !self.spec.doors[i].breakable || self.doors[i].blow_timer > 0.0 {
            return true;
        }
        self.doors[i].blow_timer = BLOW_EVERY_S;
        self.doors[i].blows += 1;
        if self.doors[i].blows >= BLOWS_TO_BREAK {
            self.smash_door(name, audio);
        } else {
            let at = self.spec.doors[i].closed_box().0;
            audio.play_3d(AudioCue::LogCrash, at, 0.8, 0.05);
            self.visual_event(VisualEventKind::DoorSlam, at, 0.8);
        }
        true
    }

    /// Breaks a door out of its frame. It ends up flat on the floor behind the frame.
    pub fn smash_door(&mut self, name: &str, audio: &mut impl AudioSink) {
        let Some(i) = self.door_index(name).filter(|&i| !self.doors[i].broken) else {
            return;
        };
        self.set_door(i, true, audio);
        self.doors[i].broken = true;
        self.doors[i].opened = 1.0;
        let door = &self.spec.doors[i];
        let at = door.closed_box().0;
        let side = if door.swing * door.width < 0.0 { 1.0 } else { -1.0 };
        let across = if door.along_x { Vec3::Z } else { Vec3::X };
        let mut leaf = door.leaf(0.0);
        leaf.position = at + across * (side * door.height * 0.55);
        leaf.position.y = door.hinge.y + 0.06;
        leaf.rotation = uc_core::Quat::from_axis_angle(
            if door.along_x { Vec3::X } else { Vec3::Z },
            std::f32::consts::FRAC_PI_2,
        ) * leaf.rotation;
        self.world.transforms.insert(self.doors[i].entity, leaf);
        audio.play_3d(AudioCue::CrateSmash, at, 1.0, 0.03);
        self.pending_sounds.push(SoundEvent {
            origin: at,
            loudness: 1.8,
        });
        self.visual_event(VisualEventKind::DoorSmashed, at, 1.0);
        self.impact(0.7);
    }

    pub(crate) fn step_doors(&mut self, player: Vec3, audio: &mut impl AudioSink) {
        for i in 0..self.doors.len() {
            self.doors[i].blow_timer = (self.doors[i].blow_timer - FIXED_DT).max(0.0);
            let slams = self.spec.doors[i].slams_in.as_deref();
            let due = slams.is_some_and(|area| self.spec.in_area(area, player));
            if due && !self.doors[i].jammed && !self.doors[i].broken {
                let name = self.spec.doors[i].name.clone();
                self.jam_door(&name, audio);
            }
            let door = &mut self.doors[i];
            let target = if door.wants_open { 1.0 } else { 0.0 };
            if door.broken || door.opened == target {
                continue;
            }
            let step = FIXED_DT / if door.wants_open { OPEN_S } else { SLAM_S };
            door.opened += (target - door.opened).clamp(-step, step);
            // Eases out, so the leaf comes to rest instead of stopping dead.
            let t = door.opened * (2.0 - door.opened);
            let leaf = self.spec.doors[i].leaf(t);
            self.world.transforms.insert(door.entity, leaf);
        }
    }
}
