//! Sound that depends on where the player is and how hard they run: rooms, far noises, breath.
//! Listens to the simulation and never changes it.

use uc_audio::{AudioSink, KiraAudioEngine, Layer};
use uc_core::{AudioCue, MusicState, Vec3};
use uc_physics::{PhysicsBackend, RapierPhysics};
use uc_world::WorldSpec;

use crate::camera::Surroundings;
use crate::surfaces::{Surface, box_surface};

/// What the names of the zones and areas around a point say about it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Spot {
    pub(super) cafe: bool,
    kitchen: bool,
    /// A flat or a stairwell, with neighbours behind the walls.
    home: bool,
    /// Pipes that drip.
    damp: bool,
}

impl Spot {
    pub(super) fn at(spec: &WorldSpec, feet: Vec3) -> Self {
        let chest = feet + Vec3::Y;
        let zones = spec.zones.iter().filter(|z| z.contains_point(chest)).map(|z| z.id.0.as_str());
        let areas = spec.areas.iter().filter(|a| a.contains_xz(feet)).map(|a| a.id.as_str());
        let mut spot = Self::default();
        for name in zones.chain(areas) {
            let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
            spot.kitchen |= has(&["kitchen", "storeroom"]);
            spot.cafe |= has(&["cafe", "last_shift"]);
            spot.home |= has(&["flat", "stairs", "house"]);
            spot.damp |= has(&["laundry", "service", "cellar", "storeroom"]);
        }
        spot.cafe &= !spot.kitchen;
        spot
    }
}

/// The sound of a step on what lies under `feet`.
pub(super) fn footstep(spec: &WorldSpec, feet: Vec3) -> AudioCue {
    let under = spec
        .static_boxes
        .iter()
        .filter(|b| {
            let (gap, half) = ((feet - b.center).abs(), b.half_extents);
            let below = feet.y - (b.center.y + half.y);
            gap.x <= half.x && gap.z <= half.z && (-0.12..0.25).contains(&below)
        })
        .max_by(|a, b| (a.center.y + a.half_extents.y).total_cmp(&(b.center.y + b.half_extents.y)));
    let Some(floor) = under else {
        return AudioCue::FootstepStone;
    };
    let named = |words: &[&str]| words.iter().any(|w| floor.name.contains(w));
    match box_surface(floor.material_id, &floor.name, false) {
        Surface::Timber => AudioCue::FootstepWood,
        Surface::Metal | Surface::Girder | Surface::SteelDoor => AudioCue::FootstepMetal,
        Surface::Tile => AudioCue::FootstepTile,
        _ if named(&["tile", "lino"]) => AudioCue::FootstepTile,
        _ if named(&["wood", "parquet", "plank"]) => AudioCue::FootstepWood,
        _ => AudioCue::FootstepStone,
    }
}

/// Whether something solid stands between the ear and a sound.
pub(super) fn walled(physics: &RapierPhysics, ear: Vec3, source: Vec3) -> bool {
    let way = source + Vec3::Y * 0.6 - ear;
    let distance = way.length();
    // The last stretch is left out, because a sound may come from inside a box.
    distance > 2.5 && physics.raycast(ear, way / distance, distance - 0.9).is_some()
}

/// What the senses follow from frame to frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scene {
    pub(super) feet: Vec3,
    pub(super) space: Surroundings,
    pub(super) spot: Spot,
    /// Part of a full sprint.
    pub(super) rush: f32,
    pub(super) stamina: f32,
    /// The city is under attack and the part of the story has its own music.
    pub(super) city: bool,
    pub(super) music: MusicState,
    pub(super) nearest: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Senses {
    /// 0 rested, 1 gasping.
    effort: f32,
    breath_in: f32,
    drip_in: f32,
    far_in: f32,
    dice: u32,
}

impl Default for Senses {
    fn default() -> Self {
        Self { effort: 0.0, breath_in: 0.5, drip_in: 3.0, far_in: 7.0, dice: 0x51AB }
    }
}

impl Senses {
    /// 0 to 1. Not the simulation's dice: this only varies sounds.
    fn roll(&mut self) -> f32 {
        self.dice = self.dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.dice >> 16) as f32 / 65536.0
    }

    fn around(&mut self, feet: Vec3, reach: f32) -> Vec3 {
        let angle = self.roll() * std::f32::consts::TAU;
        feet + Vec3::new(angle.cos() * reach, 1.5, angle.sin() * reach)
    }

    /// `level` is the effects volume, 0 to 1.
    pub(super) fn update(&mut self, audio: &mut KiraAudioEngine, scene: &Scene, level: f32, dt: f32) {
        let hush = scene.music == MusicState::Hush;
        let Surroundings { indoors, tight } = scene.space;
        audio.set_space(indoors, indoors * (1.0 - 0.4 * tight));
        let on = |yes: bool, amount: f32| if yes && !hush { amount } else { 0.0 };
        audio.set_layer(Layer::Kitchen, on(scene.spot.kitchen, 0.7));
        audio.set_layer(Layer::NeighbourRadio, on(scene.spot.home, 0.8));
        audio.set_layer(Layer::City, on(scene.city, 0.7));
        audio.set_layer(Layer::RunWind, scene.rush * 0.55 * (1.0 - 0.5 * indoors));

        // Breath: louder and faster the longer the run, then slowly calmer.
        let goal = scene.rush.max((1.0 - scene.stamina) * 0.9);
        let rate = if goal > self.effort { 0.35 } else { 0.22 };
        self.effort += (goal - self.effort) * (1.0 - (-rate * dt).exp());
        self.breath_in -= dt;
        if self.effort > 0.18 && self.breath_in <= 0.0 {
            self.breath_in = 1.7 - 0.95 * self.effort;
            let pitch = 0.92 + 0.22 * self.effort;
            let mouth = scene.feet + Vec3::Y * 1.5;
            audio.play_at(AudioCue::Breath, mouth, 0.34 * self.effort * level, pitch, 0.05, false);
        }

        self.drip_in -= dt;
        if scene.spot.damp && !hush && self.drip_in <= 0.0 {
            self.drip_in = 1.6 + 3.6 * self.roll();
            let at = self.around(scene.feet, 4.0);
            audio.play_3d(AudioCue::Drip, at, 0.28 * level, 0.12);
        }
        // Far noises stop when it has to be quiet, and when a monster is close enough that the
        // player listens for it.
        self.far_in -= dt;
        if scene.city && !hush && scene.nearest > 14.0 && self.far_in <= 0.0 {
            self.far_in = 9.0 + 14.0 * self.roll();
            let (cue, loud) = if self.roll() < 0.35 {
                (AudioCue::FarScream, 0.8)
            } else {
                (AudioCue::FarThud, 1.6)
            };
            let at = self.around(scene.feet, 22.0);
            audio.play_at(cue, at, loud * level, 1.0, 0.1, indoors > 0.5);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn places_are_told_apart_by_their_names() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/unquenched/worlds/stage2_edgewall_prologue.ron");
        let mut spec = WorldSpec::load_ron(&file).unwrap();
        let zone = spec.zones[0].clone();
        let middle = (zone.bounds_min + zone.bounds_max) * 0.5;
        spec.zones.truncate(1);
        spec.areas.clear();
        for (name, cafe, kitchen, home) in [
            ("last_shift", true, false, false),
            ("cafe_kitchen", false, true, false),
            ("flat", false, false, true),
            ("oil_lane", false, false, false),
        ] {
            spec.zones[0].id.0 = name.into();
            let spot = Spot::at(&spec, middle - Vec3::Y);
            assert_eq!((spot.cafe, spot.kitchen, spot.home), (cafe, kitchen, home), "{name}");
        }
        assert_eq!(Spot::at(&spec, Vec3::splat(9000.0)), Spot::default());
    }

    #[test]
    fn a_wall_dulls_what_is_behind_it() {
        let mut physics = RapierPhysics::new();
        physics.add_static_box(Vec3::new(3.0, 1.5, 0.0), Vec3::new(0.1, 1.5, 2.0));
        physics.refresh_queries();
        let ear = Vec3::Y * 1.5;
        assert!(walled(&physics, ear, Vec3::new(8.0, 0.0, 0.0)));
        assert!(!walled(&physics, ear, Vec3::new(-8.0, 0.0, 0.0)));
        assert!(!walled(&physics, ear, Vec3::new(1.0, 0.0, 0.0)));
    }
}
