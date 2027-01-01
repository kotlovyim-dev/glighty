//! Things the hero can pick up, told apart by their outline from three metres away. They are
//! drawn from the running world, so one that was taken is gone. Names are `item_<what>...`.

use uc_core::{Quat, Vec3};

use super::Shape;
use crate::surfaces::Surface;

/// One simple shape of an item, in metres around the middle of its box.
pub(crate) struct Bit {
    pub(crate) shape: Shape,
    pub(crate) surface: Surface,
    pub(crate) tone: f32,
    pub(crate) at: Vec3,
    pub(crate) half: Vec3,
    pub(crate) turn: Quat,
    /// Picture of `glyph` in ink_ember.wgsl, for paper and labels.
    pub(crate) picture: Option<u32>,
}

const SQUIGGLES: u32 = 13;

struct Maker {
    bits: Vec<Bit>,
    /// Turns "x along, y up, z towards the viewer" into the directions of the box.
    turn: Quat,
}

impl Maker {
    fn add(&mut self, shape: Shape, surface: Surface, tone: f32, at: [f32; 3], half: [f32; 3]) {
        self.bits.push(Bit {
            shape,
            surface,
            tone,
            at: self.turn * Vec3::from(at),
            half: Vec3::from(half),
            turn: self.turn,
            picture: None,
        });
    }

    fn cube(&mut self, surface: Surface, tone: f32, at: [f32; 3], half: [f32; 3]) {
        self.add(Shape::Cube, surface, tone, at, half);
    }

    /// Standing cylinder.
    fn can(&mut self, surface: Surface, tone: f32, at: [f32; 3], r: f32, half: f32) {
        self.add(Shape::Cylinder, surface, tone, at, [r, half, r]);
    }

    /// Turns the last shape around its own middle.
    fn tilt(&mut self, by: Quat) {
        if let Some(b) = self.bits.last_mut() {
            b.turn *= by;
        }
    }

    /// Flat ring of short bars facing the viewer.
    fn ring(&mut self, tone: f32, at: [f32; 3], r: f32, thick: f32) {
        for i in 0..10 {
            let a = i as f32 * std::f32::consts::TAU / 10.0;
            let p = [at[0] + a.cos() * r, at[1] + a.sin() * r, at[2]];
            self.cube(Surface::Metal, tone, p, [thick, r * 0.34, thick]);
            self.tilt(Quat::from_rotation_z(a));
        }
    }

    fn picture(&mut self, n: u32) {
        if let Some(b) = self.bits.last_mut() {
            b.picture = Some(n);
        }
    }
}

/// What a monster leaves behind: a faceted ember stone, 11 cm across, in a cracked black shell.
/// Its middle is the origin.
pub(crate) fn core(seed: f32) -> Vec<Bit> {
    let mut m = Maker {
        bits: Vec::new(),
        turn: Quat::from_rotation_y(seed * std::f32::consts::TAU),
    };
    // Three cubes through each other make a stone with many faces. The tone is how hot they are.
    for (k, half, heat) in [(0.0, 0.034, 0.9), (1.0, 0.032, 1.7), (2.0, 0.030, 2.8)] {
        m.cube(Surface::Lamp, heat, [0.0; 3], [half; 3]);
        m.tilt(Quat::from_rotation_y(k * 1.1) * Quat::from_rotation_x(0.6 + k * 0.5));
    }
    // Plates of the shell, with one side broken open.
    for i in 0..9 {
        let y = 0.9 - 1.8 * (i as f32 + 0.5) / 9.0;
        let a = i as f32 * 2.399_963;
        if i == 2 || i == 5 {
            continue;
        }
        let flat = (1.0 - y * y).sqrt();
        let out = Vec3::new(a.cos() * flat, y, a.sin() * flat);
        let size = 0.019 + 0.005 * ((i * 7 % 5) as f32 / 4.0);
        let tone = 0.05 + 0.03 * (i % 3) as f32;
        m.cube(
            Surface::Plain,
            tone,
            (out * 0.046).into(),
            [size, 0.007, size],
        );
        m.tilt(Quat::from_rotation_arc(Vec3::Y, out) * Quat::from_rotation_y(a * 1.7));
    }
    m.bits
}

/// Shapes of the item standing in a box of this half size. `None`: not an item.
pub(crate) fn item(name: &str, half: Vec3) -> Option<Vec<Bit>> {
    let what = name.strip_prefix("item_")?;
    let has = |words: &[&str]| words.iter().any(|w| what.contains(w));
    // Long side along x, unless the box is thinnest that way: then it hangs on a wall.
    let side = half.z > half.x;
    let turn = if side {
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)
    } else {
        Quat::IDENTITY
    };
    let (l, h, w) = (half.x.max(half.z), half.y, half.x.min(half.z));
    let mut m = Maker {
        bits: Vec::new(),
        turn,
    };
    let steel = Surface::Metal;
    let pi2 = std::f32::consts::FRAC_PI_2;
    if has(&["handle"]) {
        // Lever of a bolt: a square socket, a steel arm, a dark grip and a white tag on a string.
        let long = l.clamp(0.14, 0.22);
        let roll = Quat::from_rotation_z(pi2);
        m.cube(
            steel,
            0.62,
            [-long * 0.82, 0.032 - h, 0.0],
            [0.030, 0.032, 0.030],
        );
        m.cube(
            Surface::Plain,
            0.05,
            [-long * 0.82, 0.032 - h, 0.031],
            [0.014, 0.014, 0.002],
        );
        m.can(
            steel,
            0.82,
            [-long * 0.1, 0.034 - h, 0.0],
            0.013,
            long * 0.62,
        );
        m.tilt(roll);
        m.can(
            Surface::Plain,
            0.12,
            [long * 0.66, 0.034 - h, 0.0],
            0.021,
            long * 0.34,
        );
        m.tilt(roll);
        m.can(steel, 0.82, [long * 1.02, 0.034 - h, 0.0], 0.024, 0.006);
        m.tilt(roll);
        m.cube(
            Surface::Sign,
            0.94,
            [-long * 0.25, 0.006 - h, 0.055],
            [0.046, 0.003, 0.026],
        );
        m.tilt(Quat::from_rotation_y(0.3));
    } else if has(&["toy"]) {
        // A cloth dog sitting up: one ear, a dark nose, a collar, a patch. The bed it waits on is
        // softer than its box knows, so it sits a little higher.
        let fur = Surface::Cloth;
        let dark = Surface::Plain;
        let g = 0.055 - h;
        m.can(fur, 0.84, [-0.010, 0.062 + g, 0.0], 0.046, 0.062);
        m.tilt(Quat::from_rotation_z(-0.18));
        m.cube(fur, 0.92, [0.018, 0.160 + g, 0.0], [0.040, 0.037, 0.042]);
        m.cube(fur, 0.80, [0.068, 0.147 + g, 0.0], [0.022, 0.020, 0.024]);
        m.cube(dark, 0.03, [0.090, 0.158 + g, 0.0], [0.007, 0.009, 0.012]);
        m.cube(fur, 0.30, [0.008, 0.160 + g, 0.050], [0.020, 0.042, 0.007]);
        m.tilt(Quat::from_rotation_x(-0.25));
        m.can(dark, 0.07, [0.004, 0.118 + g, 0.0], 0.041, 0.007);
        for z in [-1.0, 1.0] {
            m.cube(
                dark,
                0.03,
                [0.058, 0.176 + g, z * 0.022],
                [0.004, 0.008, 0.007],
            );
            // Front paws on the blanket, hind legs stretched forward.
            m.can(fur, 0.80, [0.040, 0.046 + g, z * 0.026], 0.014, 0.046);
            m.tilt(Quat::from_rotation_z(0.35));
            m.can(fur, 0.74, [0.045, 0.014 + g, z * 0.056], 0.017, 0.044);
            m.tilt(Quat::from_rotation_y(-z * 0.35) * Quat::from_rotation_z(pi2));
        }
        m.can(fur, 0.80, [-0.072, 0.040 + g, 0.0], 0.010, 0.034);
        m.tilt(Quat::from_rotation_z(0.9));
        m.cube(fur, 0.40, [0.034, 0.078 + g, 0.008], [0.008, 0.020, 0.018]);
    } else if has(&["prybar"]) {
        // A steel bar with a claw bent up at one end and a flat blade at the other.
        let roll = Quat::from_rotation_z(pi2);
        m.can(steel, 0.45, [0.0, 0.016 - h, 0.0], 0.012, l * 0.84);
        m.tilt(roll);
        m.can(steel, 0.55, [l * 0.92, 0.045 - h, 0.0], 0.013, 0.045);
        m.tilt(Quat::from_rotation_z(-0.75));
        m.cube(steel, 0.80, [l * 1.0, 0.085 - h, 0.0], [0.006, 0.022, 0.020]);
        m.cube(steel, 0.75, [-l * 0.92, 0.012 - h, 0.0], [0.045, 0.005, 0.019]);
    } else if has(&["key"]) {
        // Big old key on a ring with a white tag. Hanging or lying.
        let hangs = h > w;
        if !hangs {
            m.turn = turn * Quat::from_rotation_x(-pi2);
        }
        let k = (if hangs { h } else { l } / 0.08).clamp(1.0, 1.6);
        m.ring(0.80, [0.0, 0.050 * k, 0.0], 0.026 * k, 0.0055 * k);
        m.cube(
            steel,
            0.80,
            [0.0, -0.020 * k, 0.0],
            [0.006 * k, 0.046 * k, 0.005],
        );
        for (y, x) in [(-0.062, 0.018), (-0.046, 0.014), (-0.032, 0.018)] {
            let at = [x * 0.6 * k, y * k, 0.0];
            m.cube(steel, 0.80, at, [x * k, 0.0055 * k, 0.005]);
        }
        let at = [0.050 * k, 0.028 * k, 0.004];
        m.cube(Surface::Sign, 0.85, at, [0.030 * k, 0.019 * k, 0.002]);
        m.tilt(Quat::from_rotation_z(-0.5));
        m.picture(SQUIGGLES);
    } else if has(&["fuse"]) {
        // White porcelain with two bright caps: nothing else on a shelf looks like it.
        let (r, long) = (0.030, l.clamp(0.07, 0.12));
        let roll = Quat::from_rotation_z(pi2);
        for (tone, x, r, hy) in [
            (0.92, 0.0, r, long * 0.62),
            (0.70, -long * 0.78, r * 1.16, long * 0.20),
            (0.70, long * 0.78, r * 1.16, long * 0.20),
            (0.50, -long * 1.06, r * 0.35, long * 0.12),
            (0.50, long * 1.06, r * 0.35, long * 0.12),
        ] {
            let white = tone > 0.9;
            let s = if white { Surface::China } else { steel };
            m.can(s, tone, [x, r - h, 0.0], r, hy);
            m.tilt(roll);
        }
        m.cube(
            Surface::China,
            0.08,
            [0.0, 0.030 - h, 0.0],
            [long * 0.10, 0.031, 0.031],
        );
    } else if has(&["oil"]) {
        // Canister with a slanted neck and a handle, and a black drop on a white label.
        let (l, w) = (l.clamp(0.10, 0.18), w.clamp(0.07, 0.12));
        let top = h * 0.52;
        let paint = Surface::CarPaint;
        m.cube(
            paint,
            0.50,
            [0.0, (top - h) * 0.5, 0.0],
            [l, (top + h) * 0.5, w],
        );
        for z in [-1.0, 1.0] {
            let at = [0.0, (top - h) * 0.5, z * w];
            m.cube(steel, 0.24, at, [l * 0.9, 0.008, 0.006]);
            m.tilt(Quat::from_rotation_z(0.72));
        }
        m.cube(
            steel,
            0.60,
            [-l * 0.1, h * 0.92, 0.0],
            [l * 0.55, 0.012, 0.014],
        );
        for x in [-0.6, 0.4] {
            let at = [x * l, (top + h * 0.92) * 0.5, 0.0];
            m.cube(steel, 0.60, at, [0.012, (h * 0.92 - top) * 0.5, 0.012]);
        }
        m.can(steel, 0.66, [l * 0.86, h * 0.74, 0.0], 0.028, h * 0.30);
        m.tilt(Quat::from_rotation_z(-0.5));
        for z in [-1.0, 1.0] {
            let at = [0.0, (top - h) * 0.5, z * (w + 0.008)];
            m.cube(Surface::Plain, 0.86, at, [l * 0.44, l * 0.5, 0.002]);
            let drop = [0.0, (top - h) * 0.5 - 0.008, z * (w + 0.011)];
            m.cube(Surface::Plain, 0.03, drop, [l * 0.17, l * 0.17, 0.002]);
            m.tilt(Quat::from_rotation_z(std::f32::consts::FRAC_PI_4));
        }
    } else if has(&["cloth", "rag"]) {
        // Folded white sheets, one corner hanging.
        for i in 0..4 {
            let k = i as f32;
            let tone = if i % 2 == 0 { 0.86 } else { 0.70 };
            let y = -h + 0.018 + k * 0.034;
            m.cube(
                Surface::Cloth,
                tone,
                [0.0, y, 0.0],
                [l * (0.95 - 0.04 * k), 0.016, w * 0.9],
            );
            m.tilt(Quat::from_rotation_y(0.05 * (k - 1.5)));
        }
        m.cube(
            Surface::Cloth,
            0.80,
            [l * 0.5, -h - 0.02, w * 0.93],
            [l * 0.3, 0.09, 0.006],
        );
    } else if has(&["rope"]) {
        // Coil with a loose end.
        let r = l.min(w).clamp(0.10, 0.24) * 0.78;
        for k in 0..3 {
            for i in 0..12 {
                let a = (i as f32 + 0.3 * k as f32) * std::f32::consts::TAU / 12.0;
                let r = r * (1.0 - 0.07 * k as f32);
                let at = [a.cos() * r, -h + 0.025 + 0.042 * k as f32, a.sin() * r];
                m.can(Surface::Sandbag, 0.78, at, 0.022, r * 0.29);
                m.tilt(Quat::from_rotation_y(-a) * Quat::from_rotation_x(pi2));
            }
        }
        m.can(
            Surface::Sandbag,
            0.78,
            [r * 1.2, -h + 0.02, r * 0.6],
            0.020,
            0.16,
        );
        m.tilt(Quat::from_rotation_y(0.9) * Quat::from_rotation_x(pi2));
    } else if has(&["bell"]) {
        let n = if has(&["bells"]) { 3 } else { 1 };
        for i in 0..n {
            let x = (i as f32 - (n - 1) as f32 * 0.5) * 0.11;
            for (r, y, hy) in [
                (0.046, 0.012, 0.012),
                (0.037, 0.04, 0.02),
                (0.026, 0.07, 0.012),
            ] {
                m.can(steel, 0.86, [x, y - h, 0.0], r, hy);
            }
            m.can(Surface::Timber, 0.30, [x, 0.115 - h, 0.0], 0.013, 0.035);
        }
    } else if has(&["soup", "tray"]) {
        m.cube(
            Surface::Timber,
            0.30,
            [0.0, 0.01 - h, 0.0],
            [l * 1.2, 0.010, w],
        );
        m.can(Surface::China, 0.92, [0.0, 0.05 - h, 0.0], 0.075, 0.030);
        m.can(Surface::China, 0.34, [0.0, 0.081 - h, 0.0], 0.066, 0.002);
        m.cube(steel, 0.8, [0.11, 0.026 - h, 0.0], [0.010, 0.004, 0.075]);
    } else if has(&["bandage", "medic"]) {
        // White box with a dark cross, a roll beside it.
        m.cube(
            Surface::Plain,
            0.90,
            [-l * 0.25, 0.055 - h, 0.0],
            [l * 0.6, 0.055, w * 0.8],
        );
        for half in [[0.040, 0.013, 0.002], [0.013, 0.040, 0.002]] {
            m.cube(
                Surface::Plain,
                0.05,
                [-l * 0.25, 0.055 - h, w * 0.8 + 0.002],
                half,
            );
            let top = [half[0], 0.002, half[1]];
            m.cube(Surface::Plain, 0.05, [-l * 0.25, 0.112 - h, 0.0], top);
        }
        m.can(
            Surface::Cloth,
            0.95,
            [l * 0.62, 0.035 - h, 0.02],
            0.038,
            0.035,
        );
    } else if has(&["note", "letter", "pass", "map", "page"]) {
        // A sheet lying down, or pinned to a wall.
        let small = has(&["pass"]);
        let (a, b) = if small { (0.070, 0.045) } else { (0.10, 0.14) };
        if h <= w {
            m.turn = turn * Quat::from_rotation_x(-pi2);
        }
        m.cube(Surface::Sign, 0.92, [0.0, 0.0, 0.0], [a, b, 0.003]);
        m.tilt(Quat::from_rotation_z(0.12));
        m.picture(SQUIGGLES);
        if small {
            m.cube(
                Surface::Plain,
                0.10,
                [-0.035, 0.008, 0.005],
                [0.020, 0.026, 0.002],
            );
            m.tilt(Quat::from_rotation_z(0.12));
        }
    } else {
        m.cube(Surface::Plain, 0.85, [0.0; 3], [l, h, w]);
    }
    Some(m.bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_keep_their_place_and_are_never_orange() {
        for name in [
            "key_four", "fuse", "oil", "cloth", "rope", "bell", "soup", "pass", "bandage", "odd",
            "handle", "toy",
        ] {
            let half = Vec3::new(0.12, 0.10, 0.08);
            let bits = item(&format!("item_{name}"), half).expect("an item");
            assert!(!bits.is_empty(), "{name}");
            for b in &bits {
                assert!(
                    b.at.length() + b.half.length() < 0.8,
                    "{name} reaches too far"
                );
                assert!(
                    !matches!(b.surface, Surface::Beacon | Surface::Lamp),
                    "{name}"
                );
            }
        }
        assert!(item("crate_a", Vec3::ONE).is_none());
    }

    #[test]
    fn a_core_is_a_small_stone_that_glows_through_a_dark_shell() {
        let bits = core(0.3);
        let reach = (bits.iter())
            .map(|b| b.at.length() + b.half.min_element())
            .fold(0.0, f32::max);
        assert!((0.04..0.07).contains(&reach), "{reach}");
        assert!(bits.iter().any(|b| b.surface == Surface::Lamp));
        assert!(
            bits.iter()
                .any(|b| b.surface != Surface::Lamp && b.tone < 0.15)
        );
    }
}
