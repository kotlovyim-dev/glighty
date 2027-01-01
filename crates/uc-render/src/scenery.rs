//! Visual-only set dressing generated from a level. Never part of the simulation.
//!
//! Everything is a box, a gable or a cylinder, so the whole district is a handful of instanced
//! draws. Rules the generator keeps:
//! - nothing knee-high or taller stands where the hero can walk, unless it is flat on a wall;
//! - anything crossing a street hangs above head and camera height;
//! - nothing covers breakables, hiding places, gates, people or the Rift.

use uc_core::{DeterministicRng, Mat4, Quat, RngService, RunSeed, Vec3};
use uc_world::{StaticBoxSpec, WorldSpec, WorldTheme};

use crate::surfaces::{Look, Surface};

mod city;
pub(crate) mod items;

/// Unit shapes the renderer can instance (all span -1..1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Cube = 0,
    /// Upright cylinder.
    Cylinder = 1,
    /// Roof prism: base at y = -1, ridge along z at y = 1.
    Gable = 2,
}

pub(crate) const SHAPE_COUNT: usize = 3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub(crate) shape: Shape,
    pub(crate) model: Mat4,
    pub(crate) color: f32,
    pub(crate) surface: Surface,
    pub(crate) seed: f32,
    /// Own glow, only for lamp glass.
    pub(crate) ember: f32,
    /// Upper storeys and roofs: hidden when the camera looks down from above them.
    pub(crate) tall: bool,
    /// 0: always there, 1: only before the attack, 2: only after it.
    pub(crate) phase: u8,
    /// Room the phase belongs to, counted from 1.
    pub(crate) zone: u8,
}

/// Room under a roof. It has its own light, and lamps outside do not shine into it.
#[derive(Clone, Debug)]
pub(crate) struct Room {
    pub(crate) lo: Vec3,
    pub(crate) hi: Vec3,
    /// Middle of its windows, if it has any.
    pub(crate) windows: Option<Vec3>,
    pub(crate) look: Look,
    /// Whose home it is: 0 a family, 1 a pupil, 2 somebody who repairs things, 3 an old
    /// couple, 4 a seamstress.
    pub(crate) owner: u8,
}

impl Room {
    pub(crate) fn holds(&self, p: Vec3) -> bool {
        p.cmpgt(self.lo).all() && p.cmplt(self.hi).all()
    }
}

/// Something that moves or smokes in a room, drawn as an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Emit {
    Steam,
    Drip,
    Tap,
    Moths,
    Smoke,
    Glow,
    /// Small lit scale of a radio.
    Dial,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Emitter {
    pub(crate) kind: Emit,
    pub(crate) pos: Vec3,
    pub(crate) zone: u8,
    pub(crate) phase: u8,
}

/// Decoration of one level.
pub(crate) struct Scenery {
    pub(crate) pieces: Vec<Piece>,
    /// Tops of burning oil drums.
    pub(crate) fires: Vec<Vec3>,
    /// Small levels take the upper storeys off for overview cameras.
    pub(crate) cutaway: bool,
    pub(crate) rooms: Vec<Room>,
    pub(crate) emitters: Vec<Emitter>,
}

const CELL: f32 = 0.25;

/// Ground the hero can reach, found by flooding outwards from the spawn point.
struct Reach {
    min_x: f32,
    min_z: f32,
    w: usize,
    d: usize,
    open: Vec<bool>,
}

impl Reach {
    fn new(spec: &WorldSpec) -> Self {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for b in spec.static_boxes.iter().filter(|b| b.collidable) {
            lo = lo.min(b.center - b.half_extents);
            hi = hi.max(b.center + b.half_extents);
        }
        if lo.x > hi.x {
            lo = Vec3::ZERO;
            hi = Vec3::ZERO;
        }
        let w = ((hi.x - lo.x) / CELL).ceil().max(1.0) as usize;
        let d = ((hi.z - lo.z) / CELL).ceil().max(1.0) as usize;
        let mut blocked = vec![false; w * d];
        // Doors open, grilles rise: what lies behind them is part of the way.
        let moves = |b: &StaticBoxSpec| {
            ["door_", "grille_", "cordon_"]
                .iter()
                .any(|w| b.name.starts_with(w))
        };
        for b in spec
            .static_boxes
            .iter()
            .filter(|b| b.collidable && !moves(b))
        {
            // Floors end below the ankle, lintels start above the head.
            if b.center.y + b.half_extents.y < 0.2 || b.center.y - b.half_extents.y > 1.8 {
                continue;
            }
            let cells = |c: f32, h: f32, min: f32, n: usize| {
                let from = ((c - h - min) / CELL).floor() - 1.0;
                let to = ((c + h - min) / CELL).ceil() + 1.0;
                (from.max(0.0) as usize).min(n)..(to.max(0.0) as usize).min(n)
            };
            for iz in cells(b.center.z, b.half_extents.z, lo.z, d) {
                for ix in cells(b.center.x, b.half_extents.x, lo.x, w) {
                    let x = lo.x + (ix as f32 + 0.5) * CELL;
                    let z = lo.z + (iz as f32 + 0.5) * CELL;
                    if (x - b.center.x).abs() < b.half_extents.x + CELL * 0.5
                        && (z - b.center.z).abs() < b.half_extents.z + CELL * 0.5
                    {
                        blocked[iz * w + ix] = true;
                    }
                }
            }
        }
        let mut reach = Self {
            min_x: lo.x,
            min_z: lo.z,
            w,
            d,
            open: vec![false; w * d],
        };
        if let Some(start) = reach.cell(spec.player_spawn.x, spec.player_spawn.z) {
            let mut stack = vec![start];
            while let Some(c) = stack.pop() {
                if blocked[c] || reach.open[c] {
                    continue;
                }
                reach.open[c] = true;
                let (x, z) = (c % w, c / w);
                if x > 0 {
                    stack.push(c - 1);
                }
                if x + 1 < w {
                    stack.push(c + 1);
                }
                if z > 0 {
                    stack.push(c - w);
                }
                if z + 1 < d {
                    stack.push(c + w);
                }
            }
        }
        reach
    }

    fn cell(&self, x: f32, z: f32) -> Option<usize> {
        let ix = ((x - self.min_x) / CELL).floor();
        let iz = ((z - self.min_z) / CELL).floor();
        if ix < 0.0 || iz < 0.0 || ix >= self.w as f32 || iz >= self.d as f32 {
            return None;
        }
        Some(iz as usize * self.w + ix as usize)
    }

    fn at(&self, x: f32, z: f32) -> bool {
        self.cell(x, z).is_some_and(|c| self.open[c])
    }

    /// True when any part of a flat rectangle can be walked on.
    fn any_in(&self, min: Vec3, max: Vec3) -> bool {
        let mut x = min.x;
        while x <= max.x {
            let mut z = min.z;
            while z <= max.z {
                if self.at(x, z) {
                    return true;
                }
                z += CELL;
            }
            x += CELL;
        }
        false
    }
}

struct Builder {
    pieces: Vec<Piece>,
    rng: DeterministicRng,
    tall: bool,
    phase: u8,
    zone: u8,
}

impl Builder {
    fn f(&mut self) -> f32 {
        self.rng.next_f32()
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }

    fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }

    fn put(&mut self, shape: Shape, surface: Surface, color: f32, c: Vec3, half: Vec3, rot: Quat) {
        let seed = self.f();
        self.pieces.push(Piece {
            shape,
            model: Mat4::from_scale_rotation_translation(half.max(Vec3::splat(0.002)), rot, c),
            color,
            surface,
            seed,
            ember: 0.0,
            tall: self.tall,
            phase: self.phase,
            zone: if self.phase == 0 { 0 } else { self.zone },
        });
    }

    fn cube(&mut self, surface: Surface, color: f32, c: Vec3, half: Vec3) {
        self.put(Shape::Cube, surface, color, c, half, Quat::IDENTITY);
    }

    /// Square bar between two points.
    fn bar(&mut self, surface: Surface, color: f32, a: Vec3, b: Vec3, t: f32) {
        let d = b - a;
        let len = d.length();
        if len < 0.01 {
            return;
        }
        let rot = Quat::from_rotation_arc(Vec3::Y, d / len);
        self.put(
            Shape::Cube,
            surface,
            color,
            (a + b) * 0.5,
            Vec3::new(t, len * 0.5, t),
            rot,
        );
    }

    /// Hanging chain: links turned a quarter each time.
    fn chain(&mut self, top: Vec3, len: f32) {
        let n = (len / 0.085).ceil().max(1.0) as usize;
        for i in 0..n {
            let y = top.y - (i as f32 + 0.5) * len / n as f32;
            let rot = Quat::from_rotation_y(if i % 2 == 0 {
                0.0
            } else {
                std::f32::consts::FRAC_PI_2
            });
            self.put(
                Shape::Cube,
                Surface::Metal,
                0.17,
                Vec3::new(top.x, y, top.z),
                Vec3::new(0.026, 0.052, 0.009),
                rot,
            );
        }
    }

    /// Slack wire. Returns a point on it for hanging things.
    fn wire(&mut self, a: Vec3, b: Vec3, sag: f32, t: f32) {
        let n = 10;
        let at = |k: f32| a.lerp(b, k) - Vec3::Y * (sag * 4.0 * k * (1.0 - k));
        for i in 0..n {
            self.bar(
                Surface::Metal,
                0.10,
                at(i as f32 / n as f32),
                at((i + 1) as f32 / n as f32),
                t,
            );
        }
    }

    /// Iron cage with a pointed cap around a lamp flame.
    fn lamp_cage(&mut self, c: Vec3, half: Vec3) {
        let h = half + Vec3::new(0.025, 0.02, 0.025);
        for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            self.cube(
                Surface::Metal,
                0.13,
                c + Vec3::new(sx * h.x, 0.0, sz * h.z),
                Vec3::new(0.013, h.y, 0.013),
            );
        }
        self.cube(
            Surface::Metal,
            0.13,
            c - Vec3::Y * h.y,
            Vec3::new(h.x + 0.03, 0.02, h.z + 0.03),
        );
        self.cube(
            Surface::Metal,
            0.13,
            c + Vec3::Y * h.y,
            Vec3::new(h.x + 0.05, 0.02, h.z + 0.05),
        );
        self.put(
            Shape::Gable,
            Surface::Metal,
            0.12,
            c + Vec3::Y * (h.y + 0.08),
            Vec3::new(h.x + 0.03, 0.06, h.z + 0.03),
            Quat::IDENTITY,
        );
    }
}

/// One long side of a wall, with its own along / out axes.
#[derive(Clone, Copy)]
struct Face {
    /// Middle of the wall face at ground level.
    base: Vec3,
    along: Vec3,
    out: Vec3,
    half_len: f32,
    top: f32,
    thick: f32,
    color: f32,
}

impl Face {
    fn at(&self, s: f32, y: f32, d: f32) -> Vec3 {
        self.base + self.along * s + self.out * d + Vec3::Y * y
    }

    /// Half sizes given along / up / out, turned to world axes.
    fn half(&self, s: f32, y: f32, d: f32) -> Vec3 {
        (self.along * s + self.out * d).abs() + Vec3::Y * y
    }

    /// Rotation taking local x to `along` and local z to `out`.
    fn turn(&self) -> Quat {
        Quat::from_rotation_y(self.out.x.atan2(self.out.z))
    }
}

fn tumble(yaw: f32, pitch: f32, roll: f32) -> Quat {
    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(roll)
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// Free-standing timber screens that split a street. They must not grow houses or windows.
fn is_screen(b: &StaticBoxSpec) -> bool {
    let h = b.half_extents;
    b.material_id == 15 && h.y >= 1.0 && h.x.max(h.z) >= 1.0
}

fn is_wall(b: &StaticBoxSpec) -> bool {
    let h = b.half_extents;
    b.collidable
        && !is_screen(b)
        && b.mesh_asset.is_none()
        && h.y >= 1.5
        && h.x.max(h.z) >= 2.0
        && h.x.min(h.z) <= 0.9
        && b.center.y - h.y < 0.3
}

fn faces(b: &StaticBoxSpec) -> [Face; 2] {
    let h = b.half_extents;
    let (along, across, len, thick) = if h.x >= h.z {
        (Vec3::X, Vec3::Z, h.x, h.z)
    } else {
        (Vec3::Z, Vec3::X, h.z, h.x)
    };
    [1.0f32, -1.0].map(|s| {
        let out = across * s;
        Face {
            base: Vec3::new(b.center.x, 0.0, b.center.z) + out * thick,
            // Keep (along, up, out) right-handed so `turn` matches.
            along: if Vec3::Y.cross(out).dot(along) > 0.0 {
                along
            } else {
                -along
            },
            out,
            half_len: len,
            top: b.center.y + h.y,
            thick: thick * 2.0,
            color: luma(b.base_color),
        }
    })
}

/// Places decoration has to leave alone: (centre, radius).
fn keep_clear(spec: &WorldSpec) -> Vec<(Vec3, f32)> {
    let mut v = Vec::new();
    for d in &spec.destructibles {
        v.push((d.center, d.half_extents.x.max(d.half_extents.z) + 0.5));
    }
    v.extend(spec.hiding_spots.iter().map(|h| (h.position, 1.0)));
    v.extend(spec.extraction_gate.iter().map(|g| (g.position, g.radius)));
    v.extend(spec.npcs.iter().map(|n| (n.position, 1.0)));
    v.extend(spec.rift_portals.iter().map(|r| (r.position, r.radius)));
    v.extend(spec.oil_pools.iter().map(|o| (o.position, o.radius)));
    v.push((spec.player_spawn, 1.2));
    v
}

fn is_clear(zones: &[(Vec3, f32)], p: Vec3, extra: f32) -> bool {
    zones
        .iter()
        .all(|(c, r)| (c.x - p.x).hypot(c.z - p.z) > r + extra)
}

/// Builds the decoration for `spec` in world space. The same level always gives the same result.
pub(crate) fn build_scenery(spec: &WorldSpec) -> Scenery {
    let seed = spec.name.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01B3)
    });
    let mut b = Builder {
        pieces: Vec::new(),
        rng: DeterministicRng::new(RunSeed(seed)),
        tall: false,
        phase: 0,
        zone: 0,
    };
    let reach = Reach::new(spec);
    let clear = keep_clear(spec);
    if spec.theme == WorldTheme::ModernCity {
        let (fires, rooms, emitters) = city::build(&mut b, spec, &reach, &clear);
        return Scenery {
            pieces: b.pieces,
            fires,
            cutaway: !city::is_whole_city(spec),
            rooms,
            emitters,
        };
    }

    for bx in spec.static_boxes.iter().filter(|x| is_wall(x)) {
        if bx.material_id == 21 {
            continue;
        }
        for face in faces(bx) {
            dress_wall_face(&mut b, &face, &reach, &clear);
        }
        crown_wall(&mut b, bx, &reach);
    }
    for bx in &spec.static_boxes {
        dress_box(&mut b, bx, spec);
    }
    tent_roof(&mut b, spec);
    sourceless_lamps(&mut b, spec);
    street_wires(&mut b, spec, &reach);
    skyline(&mut b, spec);
    Scenery {
        pieces: b.pieces,
        fires: Vec::new(),
        cutaway: true,
        rooms: Vec::new(),
        emitters: Vec::new(),
    }
}

/// Plinth, pilasters, barred windows, bricked-up arches, pipes and rubble on one wall side.
fn dress_wall_face(b: &mut Builder, f: &Face, reach: &Reach, clear: &[(Vec3, f32)]) {
    let open = |s: f32| {
        let p = f.at(s, 0.0, 0.55);
        reach.at(p.x, p.z)
    };
    // Plinth in short stones, only where someone can see it.
    let n = (f.half_len * 2.0 / 1.1).round().max(1.0) as i32;
    let step = f.half_len * 2.0 / n as f32;
    for i in 0..n {
        let s = -f.half_len + (i as f32 + 0.5) * step;
        if !open(s) {
            continue;
        }
        let h = b.range(0.16, 0.24);
        let d = b.range(0.035, 0.07);
        b.cube(
            Surface::Dressed,
            f.color * 0.95,
            f.at(s, h, d * 0.5),
            f.half(step * 0.49, h, d * 0.5 + 0.02),
        );
    }

    // Bays between pilasters.
    let bays = (f.half_len * 2.0 / 3.4).floor().max(1.0) as i32;
    let bay = f.half_len * 2.0 / bays as f32;
    for i in 0..=bays {
        let s = (-f.half_len + i as f32 * bay).clamp(-f.half_len + 0.3, f.half_len - 0.3);
        if f.half_len < 2.4 || !open(s) || !is_clear(clear, f.at(s, 0.0, 0.0), 0.3) {
            continue;
        }
        // Too shallow to hide behind: a foot of stone narrowing upwards.
        let h = f.top * b.range(0.70, 0.86);
        b.cube(
            Surface::Dressed,
            f.color * 1.05,
            f.at(s, h * 0.25, 0.09),
            f.half(0.30, h * 0.25, 0.09),
        );
        b.cube(
            Surface::Dressed,
            f.color,
            f.at(s, h * 0.5, 0.055),
            f.half(0.23, h * 0.5, 0.055),
        );
        b.cube(
            Surface::Dressed,
            f.color * 1.12,
            f.at(s, h + 0.05, 0.07),
            f.half(0.28, 0.06, 0.08),
        );
    }
    let mut last = 9;
    for i in 0..bays {
        let s = -f.half_len + (i as f32 + 0.5) * bay;
        let p = f.at(s, 0.0, 0.0);
        if bay < 2.2 || !open(s) || !open(s - 0.8) || !open(s + 0.8) || !is_clear(clear, p, 0.4) {
            continue;
        }
        let mut pick = (b.f() * 4.0) as i32;
        if pick == last {
            pick = (pick + 1) % 4;
        }
        last = pick;
        match pick {
            0 | 3 => barred_window(b, f, s, f.top),
            1 => bricked_arch(b, f, s),
            _ => pipe_and_planks(b, f, s),
        }
    }

    // Fallen stone along the foot of the wall: ankle-high at most.
    let clusters = (f.half_len * 2.0 / 1.3) as i32;
    for _ in 0..clusters {
        let s = b.range(-f.half_len + 0.2, f.half_len - 0.2);
        let count = 3 + (b.f() * 6.0) as i32;
        if !open(s) || !b.chance(0.62) {
            continue;
        }
        for _ in 0..count {
            let r = b.range(0.025, 0.095);
            let ds = b.range(-0.45, 0.45);
            let k = b.f();
            let d = 0.08 + 0.40 * k * k + r;
            let p = f.at((s + ds).clamp(-f.half_len, f.half_len), r * 0.55, d);
            let rot = tumble(b.f() * 6.0, b.f() * 0.7, b.f() * 0.7);
            let half = Vec3::new(r * b.range(0.8, 1.5), r * 0.75, r);
            b.put(Shape::Cube, Surface::Rubble, f.color * 0.95, p, half, rot);
        }
    }
}

fn barred_window(b: &mut Builder, f: &Face, s: f32, top: f32) {
    let hw = b.range(0.34, 0.46);
    let hh = b.range(0.48, 0.62);
    let y = (top * 0.56).clamp(2.05, 2.7);
    if y + hh + 0.3 > top {
        return;
    }
    let stone = f.color * 1.18;
    b.cube(
        Surface::Window,
        0.10,
        f.at(s, y, 0.004),
        f.half(hw, hh, 0.012),
    );
    for side in [-1.0, 1.0] {
        b.cube(
            Surface::Dressed,
            stone,
            f.at(s + side * (hw + 0.08), y, 0.04),
            f.half(0.09, hh + 0.02, 0.06),
        );
        // One shutter hangs open against the wall, the other is often gone.
        if b.chance(0.6) {
            let tilt = b.range(-0.07, 0.07);
            let half = Vec3::new(hw * 0.5, hh * 0.98, 0.022);
            let c = f.at(s + side * (hw * 1.5 + 0.20), y + tilt * 0.4, 0.05);
            let rot = f.turn() * Quat::from_rotation_z(tilt);
            b.put(Shape::Cube, Surface::Timber, 0.24, c, half, rot);
        }
    }
    b.cube(
        Surface::Dressed,
        stone,
        f.at(s, y + hh + 0.09, 0.05),
        f.half(hw + 0.22, 0.10, 0.07),
    );
    b.cube(
        Surface::Dressed,
        stone,
        f.at(s, y - hh - 0.07, 0.08),
        f.half(hw + 0.20, 0.06, 0.11),
    );
    let bars = 4;
    for i in 0..bars {
        let u = -hw + (i as f32 + 0.5) * 2.0 * hw / bars as f32;
        b.cube(
            Surface::Metal,
            0.12,
            f.at(s + u, y, 0.055),
            f.half(0.013, hh, 0.013),
        );
    }
    b.cube(
        Surface::Metal,
        0.12,
        f.at(s, y + hh * 0.2, 0.055),
        f.half(hw, 0.013, 0.011),
    );
}

/// An old doorway, clearly walled up: solid masonry inside a stone arch.
fn bricked_arch(b: &mut Builder, f: &Face, s: f32) {
    let hw = b.range(0.58, 0.72);
    let spring = b.range(1.55, 1.75);
    let stone = f.color * 1.22;
    b.cube(
        Surface::Wall,
        f.color * 0.78,
        f.at(s, spring * 0.5, 0.0),
        f.half(hw, spring * 0.5, 0.022),
    );
    b.cube(
        Surface::Wall,
        f.color * 0.78,
        f.at(s, spring + hw * 0.36, 0.0),
        f.half(hw * 0.82, hw * 0.36, 0.020),
    );
    for side in [-1.0, 1.0] {
        let mut y = 0.0;
        while y < spring - 0.05 {
            let h = (spring - y).min(b.range(0.30, 0.46));
            let w = b.range(0.10, 0.15);
            b.cube(
                Surface::Dressed,
                stone,
                f.at(s + side * (hw + w), y + h * 0.5, 0.04),
                f.half(w, h * 0.49, 0.06),
            );
            y += h;
        }
    }
    let n = 9;
    for i in 0..n {
        let a = std::f32::consts::PI * (i as f32 + 0.5) / n as f32;
        let r = hw + 0.11;
        let c = f.at(s + a.cos() * r, spring + a.sin() * r, 0.045);
        let half = Vec3::new(
            0.13,
            r * std::f32::consts::PI / n as f32 * 0.5,
            if i == n / 2 { 0.10 } else { 0.065 },
        );
        b.put(
            Shape::Cube,
            Surface::Dressed,
            stone,
            c,
            half,
            f.turn() * Quat::from_rotation_z(a),
        );
    }
}

fn pipe_and_planks(b: &mut Builder, f: &Face, s: f32) {
    let x = s + b.range(-0.5, 0.5);
    b.put(
        Shape::Cylinder,
        Surface::Metal,
        0.20,
        f.at(x, f.top * 0.5, 0.075),
        Vec3::new(0.055, f.top * 0.5 - 0.05, 0.055),
        Quat::IDENTITY,
    );
    let mut y = 0.6;
    while y < f.top - 0.3 {
        b.cube(
            Surface::Metal,
            0.15,
            f.at(x, y, 0.06),
            f.half(0.085, 0.03, 0.075),
        );
        y += 1.35;
    }
    // Boards nailed over a crack.
    if b.chance(0.7) {
        for _ in 0..3 {
            let tilt = b.range(-0.35, 0.35);
            let c = f.at(
                x + 0.85 * if x > s { -1.0 } else { 1.0 },
                b.range(0.9, 2.1),
                0.03,
            );
            let half = Vec3::new(b.range(0.45, 0.75), 0.085, 0.022);
            b.put(
                Shape::Cube,
                Surface::Timber,
                0.25,
                c,
                half,
                f.turn() * Quat::from_rotation_z(tilt),
            );
        }
    }
}

/// Puts houses on walls that border the outside and a broken parapet on walls between two yards.
fn crown_wall(b: &mut Builder, bx: &StaticBoxSpec, reach: &Reach) {
    let [fa, fb] = faces(bx);
    let len = fa.half_len * 2.0;
    let n = (len / 5.2).round().max(1.0) as i32;
    let seg = len / n as f32;
    for i in 0..n {
        let s = -fa.half_len + (i as f32 + 0.5) * seg;
        let visible = |f: &Face, s: f32| {
            (-2..=2).any(|k| {
                let p = f.at(s + k as f32 * seg * 0.22, 0.0, 0.6);
                reach.at(p.x, p.z)
            })
        };
        // `fb` runs the other way along the same wall.
        let (a_open, b_open) = (visible(&fa, s), visible(&fb, -s));
        let (street, s) = match (a_open, b_open) {
            (true, false) => (fa, s),
            (false, true) => (fb, -s),
            _ => {
                parapet(b, &fa, s, seg);
                continue;
            }
        };
        // The house stands behind the wall and must not reach another yard.
        let mut depth = 0.0;
        for d in [5.5f32, 4.0, 2.6, 1.6] {
            let p0 = street.at(s - seg * 0.5, 0.0, -street.thick - 0.1);
            let p1 = street.at(s + seg * 0.5, 0.0, -street.thick - d);
            if !reach.any_in(p0.min(p1), p0.max(p1)) {
                depth = d;
                break;
            }
        }
        if depth == 0.0 {
            parapet(b, &fa, if a_open { s } else { -s }, seg);
        } else if b.chance(0.2) {
            ruin(b, &street, s, seg, depth);
        } else {
            house(b, &street, s, seg, depth);
        }
    }
}

fn parapet(b: &mut Builder, f: &Face, s: f32, seg: f32) {
    let t = f.thick * 0.5;
    let n = (seg / 0.85).round().max(1.0) as i32;
    let w = seg / n as f32;
    for i in 0..n {
        let x = s - seg * 0.5 + (i as f32 + 0.5) * w;
        b.cube(
            Surface::Dressed,
            f.color * 1.12,
            f.at(x, f.top + 0.06, -t),
            f.half(w * 0.49, 0.08, t + 0.07),
        );
        if i % 2 == 0 && b.chance(0.8) {
            let h = b.range(0.14, 0.34);
            b.cube(
                Surface::Wall,
                f.color,
                f.at(x, f.top + 0.14 + h, -t),
                f.half(w * 0.44, h, t * 0.8),
            );
        }
    }
}

/// Jettied upper storey with timber framing, leaded windows, eaves, roof and chimney.
fn house(b: &mut Builder, f: &Face, s: f32, seg: f32, depth: f32) {
    b.tall = true;
    let jetty = 0.26;
    let y0 = f.top;
    let storey = b.range(2.2, 3.5);
    let y1 = y0 + storey;
    let hs = seg * 0.5 - 0.03;
    let back = f.thick + depth;
    let stone = b.chance(0.3);
    let shade = f.color * b.range(0.85, 1.25);
    let body = if stone {
        Surface::Wall
    } else {
        Surface::Plaster
    };
    b.cube(
        body,
        shade,
        f.at(s, y0 + storey * 0.5, (jetty - back) * 0.5),
        f.half(hs, storey * 0.5, (jetty + back) * 0.5),
    );
    let wood = 0.15;
    // Joist ends and the beam they carry.
    let joists = (seg / 0.62) as i32;
    for i in 0..joists {
        let x = s - hs + (i as f32 + 0.5) * 2.0 * hs / joists as f32;
        b.cube(
            Surface::Timber,
            wood,
            f.at(x, y0 - 0.075, jetty * 0.5 + 0.03),
            f.half(0.065, 0.075, jetty * 0.5 + 0.05),
        );
    }
    b.cube(
        Surface::Timber,
        wood,
        f.at(s, y0 + 0.10, jetty + 0.03),
        f.half(hs, 0.11, 0.05),
    );
    let rail = y0 + storey * 0.42;
    if !stone {
        b.cube(
            Surface::Timber,
            wood,
            f.at(s, rail, jetty + 0.02),
            f.half(hs, 0.065, 0.035),
        );
        b.cube(
            Surface::Timber,
            wood,
            f.at(s, y1 - 0.09, jetty + 0.02),
            f.half(hs, 0.09, 0.04),
        );
    }
    let posts = (seg / 1.45).round().max(2.0) as i32;
    let gap = 2.0 * hs / posts as f32;
    for i in 0..=posts {
        let x = s - hs + i as f32 * gap;
        if !stone {
            b.cube(
                Surface::Timber,
                wood,
                f.at(x, y0 + storey * 0.5, jetty + 0.025),
                f.half(0.075, storey * 0.5, 0.04),
            );
        }
        if i == posts {
            break;
        }
        let mid = x + gap * 0.5;
        let roll = b.f();
        if roll < 0.5 {
            // Window. All dark: nobody has lit a lamp here for years.
            let hw = (gap * 0.5 - 0.14).min(0.46);
            let hh = (storey * 0.25).min(0.62);
            let wy = rail + hh + 0.12;
            b.cube(
                Surface::Window,
                0.12,
                f.at(mid, wy, jetty + 0.006),
                f.half(hw, hh, 0.012),
            );
            b.cube(
                Surface::Timber,
                wood * 1.2,
                f.at(mid, wy - hh - 0.03, jetty + 0.06),
                f.half(hw + 0.08, 0.035, 0.08),
            );
            b.cube(
                Surface::Timber,
                wood * 1.2,
                f.at(mid, wy + hh + 0.03, jetty + 0.04),
                f.half(hw + 0.05, 0.035, 0.05),
            );
            if b.chance(0.35) {
                for _ in 0..2 {
                    let c = f.at(mid, wy + b.range(-0.3, 0.3), jetty + 0.05);
                    let tilt = b.range(-0.4, 0.4);
                    b.put(
                        Shape::Cube,
                        Surface::Timber,
                        0.25,
                        c,
                        Vec3::new(hw + 0.10, 0.075, 0.02),
                        f.turn() * Quat::from_rotation_z(tilt),
                    );
                }
            }
        } else if !stone && roll < 0.85 {
            // Diagonal brace.
            let dir = if b.chance(0.5) { 1.0 } else { -1.0 };
            let a = f.at(mid - dir * gap * 0.42, y0 + 0.2, jetty + 0.012);
            let c = f.at(mid + dir * gap * 0.42, y1 - 0.2, jetty + 0.012);
            b.bar(Surface::Timber, wood, a, c, 0.045);
        }
    }

    // Roof with its ridge along the street.
    let rise = b.range(1.5, 2.7);
    let over = 0.42;
    let half_w = (jetty + back) * 0.5 + over;
    // Gable ridge runs along local z, which has to point along the street.
    let rot = Quat::from_rotation_y(f.along.x.atan2(f.along.z));
    let mid_d = (jetty - back) * 0.5;
    b.put(
        Shape::Gable,
        Surface::Roof,
        b_shade(shade),
        f.at(s, y1 + rise * 0.5, mid_d),
        Vec3::new(half_w, rise * 0.5, hs + 0.14),
        rot,
    );
    b.cube(
        Surface::Timber,
        wood,
        f.at(s, y1 - 0.02, jetty + over - 0.04),
        f.half(hs + 0.12, 0.07, 0.05),
    );
    let rafters = (seg / 0.7) as i32;
    for i in 0..rafters {
        let x = s - hs + (i as f32 + 0.5) * 2.0 * hs / rafters as f32;
        b.cube(
            Surface::Timber,
            wood,
            f.at(x, y1 - 0.05, jetty + over * 0.5),
            f.half(0.04, 0.05, over * 0.5),
        );
    }
    if b.chance(0.65) {
        let x = s + b.range(-0.6, 0.6) * hs;
        let d = mid_d + b.range(-0.2, 0.5) * half_w * 0.6;
        let top = y1 + rise + b.range(0.5, 1.3);
        b.cube(
            Surface::Wall,
            shade * 0.9,
            f.at(x, (y1 + top) * 0.5, d),
            f.half(0.34, (top - y1) * 0.5, 0.30),
        );
        b.cube(
            Surface::Dressed,
            shade,
            f.at(x, top, d),
            f.half(0.42, 0.07, 0.38),
        );
        for k in [-0.15, 0.15] {
            b.put(
                Shape::Cylinder,
                Surface::Rubble,
                shade * 0.8,
                f.at(x + k, top + 0.2, d),
                Vec3::new(0.09, 0.17, 0.09),
                Quat::IDENTITY,
            );
        }
    }
    b.tall = false;
}

fn b_shade(shade: f32) -> f32 {
    shade * 0.62
}

/// A burnt-out house: stepped wall stumps and bare rafters against the sky.
fn ruin(b: &mut Builder, f: &Face, s: f32, seg: f32, depth: f32) {
    b.tall = true;
    let hs = seg * 0.5 - 0.03;
    let t = f.thick * 0.5;
    let n = (seg / 0.6).round().max(2.0) as i32;
    let w = 2.0 * hs / n as f32;
    let peak = b.range(0.0, 1.0);
    for i in 0..n {
        let k = (i as f32 + 0.5) / n as f32;
        let slope = 1.0 - (k - peak).abs();
        let h = (slope * slope * 2.6 + b.range(-0.25, 0.35)).max(0.12) * 0.5;
        b.cube(
            Surface::Wall,
            f.color * 0.95,
            f.at(s - hs + (i as f32 + 0.5) * w, f.top + h, -t),
            f.half(w * 0.505, h, t * 0.85),
        );
    }
    // Back wall and charred frame.
    let bh = b.range(1.2, 2.4);
    b.cube(
        Surface::Wall,
        f.color * 0.7,
        f.at(s, f.top + bh * 0.5, -f.thick - depth),
        f.half(hs, bh * 0.5, 0.2),
    );
    for i in 0..4 {
        let x = s - hs + (i as f32 + 0.6) * hs * 0.5;
        let lean = b.range(-0.5, 0.5);
        let h = b.range(1.6, 3.4);
        b.bar(
            Surface::Timber,
            0.09,
            f.at(x, f.top - 0.3, -f.thick - depth * 0.35),
            f.at(x + lean, f.top + h, -f.thick - depth * 0.55),
            0.085,
        );
    }
    b.tall = false;
}

/// A hoarding nailed together from beams: posts, rails, a brace and torn planks on top.
/// Everything stays within a hand's width of the box, so its open end reads as the way round.
fn dress_screen(b: &mut Builder, bx: &StaticBoxSpec) {
    let color = luma(bx.base_color);
    for f in faces(bx) {
        let n = (f.half_len * 2.0 / 1.5).round().max(1.0) as i32;
        let reach = f.half_len - 0.09;
        for i in 0..=n {
            let s = -reach + 2.0 * reach * i as f32 / n as f32;
            let w = if i == 0 || i == n { 0.09 } else { 0.065 };
            b.bar(
                Surface::Timber,
                color * 0.62,
                f.at(s, 0.0, 0.03),
                f.at(s, f.top + 0.10, 0.03),
                w,
            );
        }
        for y in [0.16, f.top * 0.62] {
            b.bar(
                Surface::Timber,
                color * 0.72,
                f.at(-reach, y, 0.02),
                f.at(reach, y, 0.02),
                0.06,
            );
        }
        let s = -reach + 2.0 * reach * (b.f() * (n - 1) as f32).round() / n as f32;
        let step = 2.0 * reach / n as f32;
        b.bar(
            Surface::Timber,
            color * 0.55,
            f.at(s, 0.25, 0.03),
            f.at(s + step, f.top * 0.6, 0.03),
            0.05,
        );
    }
    let f = &faces(bx)[0];
    let n = (f.half_len * 2.0 / 0.30) as i32;
    for i in 0..n {
        if b.chance(0.45) {
            continue;
        }
        let s = -f.half_len + (i as f32 + 0.5) * 2.0 * f.half_len / n as f32;
        let up = b.range(0.06, 0.42);
        let lean = b.range(-0.04, 0.04);
        let back = -f.thick * 0.5;
        b.bar(
            Surface::Timber,
            color * 0.8,
            f.at(s, f.top - 0.05, back),
            f.at(s + lean, f.top + up, back),
            0.07,
        );
    }
}

/// Trim for the single boxes of a level: pillars, arches, lamps, carts, sandbags.
fn dress_box(b: &mut Builder, bx: &StaticBoxSpec, spec: &WorldSpec) {
    let (c, h) = (bx.center, bx.half_extents);
    let color = luma(bx.base_color);
    let bottom = c.y - h.y;
    let top = c.y + h.y;
    if bx.material_id == 6 {
        if crate::surfaces::is_stand_in(&bx.name) {
            return;
        }
        b.lamp_cage(c, h);
        return;
    }
    if !bx.collidable || bx.mesh_asset.is_some() {
        return;
    }
    if is_screen(bx) {
        dress_screen(b, bx);
        return;
    }
    if bx.name.contains("sandbag") {
        // A loose top row breaks the straight edge.
        let long_x = h.x >= h.z;
        let len = h.x.max(h.z);
        let wide = h.x.min(h.z);
        let n = (len * 2.0 / 0.52) as i32;
        for row in [-0.45f32, 0.45] {
            for i in 0..n {
                if b.chance(0.14) {
                    continue;
                }
                let s = -len + (i as f32 + 0.5) * 2.0 * len / n as f32 + row * 0.2;
                let turn = b.range(-0.16, 0.16)
                    + if long_x {
                        0.0
                    } else {
                        std::f32::consts::FRAC_PI_2
                    };
                let p = if long_x {
                    Vec3::new(s, 0.0, row * wide)
                } else {
                    Vec3::new(row * wide, 0.0, s)
                };
                b.put(
                    Shape::Cube,
                    Surface::Cloth,
                    color * b_tone(i),
                    Vec3::new(c.x, top + 0.055, c.z) + p,
                    Vec3::new(0.235, 0.085, wide.min(0.34) * 0.5),
                    Quat::from_rotation_y(turn),
                );
            }
        }
        return;
    }
    if bx.name.contains("cart") {
        cart_trim(b, bx, spec);
        return;
    }
    if bx.material_id == 5 && h.x <= 0.16 && h.y > 1.2 {
        b.cube(
            Surface::Metal,
            color,
            Vec3::new(c.x, bottom + 0.10, c.z),
            Vec3::new(h.x + 0.07, 0.10, h.z + 0.07),
        );
        b.cube(
            Surface::Metal,
            color,
            Vec3::new(c.x, bottom + 0.9, c.z),
            Vec3::new(h.x + 0.025, 0.05, h.z + 0.025),
        );
        b.cube(
            Surface::Metal,
            color,
            Vec3::new(c.x, top, c.z),
            Vec3::new(h.x + 0.04, 0.05, h.z + 0.04),
        );
        return;
    }
    // Free-standing pillars.
    if matches!(bx.material_id, 3 | 9) && bottom < 0.3 && h.y >= 1.1 && h.x.max(h.z) <= 1.0 {
        let grow = |d: f32| Vec3::new(h.x + d, 0.0, h.z + d);
        b.cube(
            Surface::Dressed,
            color * 0.9,
            Vec3::new(c.x, 0.17, c.z),
            grow(0.07) + Vec3::Y * 0.17,
        );
        if bx.material_id == 3 {
            b.cube(
                Surface::Dressed,
                color * 1.1,
                Vec3::new(c.x, top + 0.02, c.z),
                grow(0.10) + Vec3::Y * 0.12,
            );
            b.cube(
                Surface::Dressed,
                color,
                Vec3::new(c.x, top - 0.20, c.z),
                grow(0.05) + Vec3::Y * 0.07,
            );
            b.cube(
                Surface::Metal,
                0.14,
                Vec3::new(c.x, bottom + h.y * 1.15, c.z),
                grow(0.018) + Vec3::Y * 0.05,
            );
        }
        // Broken stump on top.
        for _ in 0..4 {
            let r = b.range(0.12, 0.26);
            let p = Vec3::new(
                c.x + b.range(-0.6, 0.6) * h.x,
                top + 0.10 + r * 0.6,
                c.z + b.range(-0.6, 0.6) * h.z,
            );
            let rot = tumble(b.f() * 6.0, b.f() * 0.5, b.f() * 0.5);
            b.put(
                Shape::Cube,
                Surface::Rubble,
                color,
                p,
                Vec3::new(r, r * 0.8, r * 0.9),
                rot,
            );
        }
        return;
    }
    // Lintels: brackets, keystone, coping and a chain on either side.
    if bottom > 3.0 && h.x.max(h.z) > 1.5 {
        let along = if h.x >= h.z { Vec3::X } else { Vec3::Z };
        let across = Vec3::new(along.z, 0.0, along.x);
        let (len, thick) = (h.x.max(h.z), h.x.min(h.z));
        let base = Vec3::new(c.x, bottom, c.z);
        // The passage is narrower than the lintel; its ends rest on the piers.
        let clear_half = spec
            .connectors
            .iter()
            .map(|k| k.width * 0.5)
            .filter(|w| *w < len)
            .fold(0.0f32, f32::max);
        if clear_half > 0.0 {
            for side in [-1.0, 1.0] {
                // A bracket needs a pier behind it, otherwise it would hang in the air.
                let behind = base + along * (side * (clear_half + 0.15)) - Vec3::Y * 0.4;
                let held = spec.static_boxes.iter().any(|p| {
                    let d = (behind - p.center).abs();
                    d.x <= p.half_extents.x && d.y <= p.half_extents.y && d.z <= p.half_extents.z
                });
                if !held {
                    continue;
                }
                for (k, (w, y)) in [(0.52f32, 0.12f32), (0.34, 0.34), (0.18, 0.55)]
                    .into_iter()
                    .enumerate()
                {
                    let hw = w * 0.5;
                    b.cube(
                        Surface::Dressed,
                        color * 0.95,
                        base + along * (side * (clear_half - hw)) - Vec3::Y * y,
                        along * hw + across * (thick * (0.80 - 0.05 * k as f32)) + Vec3::Y * 0.115,
                    );
                }
                let len = b.range(0.45, 0.8);
                b.chain(
                    base + along * (side * (clear_half - 0.75)) + across * (thick * 0.7),
                    len,
                );
            }
        }
        for side in [-1.0, 1.0] {
            let n = (len * 2.0 / 0.42).round() as i32;
            for i in 0..n {
                let s = -len + (i as f32 + 0.5) * 2.0 * len / n as f32;
                let key = i == n / 2;
                b.cube(
                    Surface::Dressed,
                    color * if key { 1.25 } else { b_tone(i) },
                    base + along * s + across * (side * thick) + Vec3::Y * (h.y * 0.72),
                    along * (len / n as f32 * 0.96)
                        + across * if key { 0.10 } else { 0.045 }
                        + Vec3::Y * (h.y * if key { 0.92 } else { 0.70 }),
                );
            }
        }
        b.tall = true;
        let rise = 0.62;
        b.put(
            Shape::Gable,
            Surface::Roof,
            color * 0.6,
            Vec3::new(c.x, top + rise, c.z),
            Vec3::new(thick + 0.45, rise, len + 0.15),
            Quat::from_rotation_y(along.x.atan2(along.z)),
        );
        b.cube(
            Surface::Timber,
            0.15,
            Vec3::new(c.x, top + 0.02, c.z),
            along * (len + 0.1) + across * (thick + 0.36) + Vec3::Y * 0.06,
        );
        b.tall = false;
    }
}

fn b_tone(i: i32) -> f32 {
    0.92 + 0.08 * ((i * 7) % 5) as f32 * 0.5
}

fn cart_trim(b: &mut Builder, bx: &StaticBoxSpec, spec: &WorldSpec) {
    let (c, h) = (bx.center, bx.half_extents);
    let long_x = h.x >= h.z;
    let along = if long_x { Vec3::X } else { Vec3::Z };
    let across = if long_x { Vec3::Z } else { Vec3::X };
    let (len, wide) = if long_x { (h.x, h.z) } else { (h.z, h.x) };
    let top = c.y + h.y;
    for side in [-1.0, 1.0] {
        // Top rail and corner posts frame the load.
        b.cube(
            Surface::Timber,
            0.22,
            Vec3::new(c.x, top - 0.06, c.z) + across * (side * wide),
            along * (len + 0.05) + across * 0.035 + Vec3::Y * 0.07,
        );
        for end in [-1.0, 1.0] {
            b.cube(
                Surface::Timber,
                0.20,
                Vec3::new(c.x, c.y, c.z) + across * (side * wide) + along * (end * (len - 0.05)),
                along * 0.05 + across * 0.045 + Vec3::Y * h.y,
            );
        }
        // Wheel flat against the side, with rim, hub and spokes.
        let r = 0.40f32.min(h.y * 0.85);
        let hub = Vec3::new(c.x, r, c.z) + across * (side * (wide + 0.045)) + along * (len * 0.15);
        let n = 14;
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let a2 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let on = |t: f32, k: f32| hub + (along * t.cos() + Vec3::Y * t.sin()) * (r * k);
            b.bar(Surface::Timber, 0.19, on(a, 0.93), on(a2, 0.93), 0.030);
            if i % 2 == 0 {
                b.bar(Surface::Timber, 0.21, hub, on(a, 0.9), 0.018);
            }
        }
        b.cube(
            Surface::Metal,
            0.14,
            hub,
            along * 0.06 + across * 0.05 + Vec3::Y * 0.06,
        );
    }
    // Tarpaulin thrown over the top, unless somebody hides right there.
    if is_clear(&keep_clear(spec), c, -0.6) || spec.hiding_spots.is_empty() {
        b.cube(
            Surface::Cloth,
            0.26,
            Vec3::new(c.x, top + 0.02, c.z),
            along * (len * 0.8) + across * (wide + 0.02) + Vec3::Y * 0.03,
        );
    }
}

/// Canvas roof over a pair of tent walls.
fn tent_roof(b: &mut Builder, spec: &WorldSpec) {
    let sides: Vec<&StaticBoxSpec> = spec
        .static_boxes
        .iter()
        .filter(|x| x.material_id == 21 && x.half_extents.z > x.half_extents.x)
        .collect();
    let (Some(w), Some(e)) = (
        sides
            .iter()
            .min_by(|p, q| p.center.x.total_cmp(&q.center.x)),
        sides
            .iter()
            .max_by(|p, q| p.center.x.total_cmp(&q.center.x)),
    ) else {
        return;
    };
    if e.center.x - w.center.x < 2.0 {
        return;
    }
    let ridge = Vec3::new((w.center.x + e.center.x) * 0.5, 5.62, w.center.z);
    b.tall = true;
    for side in [w, e] {
        let eave = Vec3::new(
            side.center.x,
            side.center.y + side.half_extents.y + 0.28,
            side.center.z,
        );
        let d = ridge - eave;
        let rot = Quat::from_rotation_z(d.y.atan2(d.x));
        b.put(
            Shape::Cube,
            Surface::Cloth,
            0.38,
            (ridge + eave) * 0.5 + Vec3::Y * 0.05,
            Vec3::new(d.length() * 0.5 + 0.12, 0.03, side.half_extents.z + 0.25),
            rot,
        );
    }
    b.tall = false;
}

/// Hangs a caged lamp on a chain wherever the level has a light without anything that glows.
fn sourceless_lamps(b: &mut Builder, spec: &WorldSpec) {
    for light in &spec.lights {
        let near_glow = spec.static_boxes.iter().any(|x| {
            x.ember_intensity > 0.3 && (x.center - light.position).length() < 1.2 + x.half_extents.y
        });
        let near_rift = spec
            .rift_portals
            .iter()
            .any(|r| (r.position - light.position).length() < 4.0);
        if near_glow || near_rift {
            continue;
        }
        let half = Vec3::new(0.10, 0.15, 0.10);
        let c = light.position + Vec3::Y * 0.12;
        b.cube(Surface::Lamp, luma(light.color).max(0.4), c, half);
        if light.color[0] > light.color[2] * 1.5
            && let Some(glass) = b.pieces.last_mut()
        {
            glass.ember = 1.5;
        }
        b.lamp_cage(c, half);
        let hook = c + Vec3::Y * 0.36;
        // A wire strung between the nearest tall walls carries it.
        let y = 5.15;
        b.chain(Vec3::new(hook.x, y - 0.10, hook.z), y - 0.10 - hook.y);
        if let Some((x0, x1)) = span_x(spec, light.position.x, light.position.z) {
            b.bar(
                Surface::Metal,
                0.12,
                Vec3::new(x0, y, hook.z),
                Vec3::new(hook.x, y - 0.10, hook.z),
                0.016,
            );
            b.bar(
                Surface::Metal,
                0.12,
                Vec3::new(hook.x, y - 0.10, hook.z),
                Vec3::new(x1, y, hook.z),
                0.016,
            );
        }
    }
}

/// Inner faces of the walls to the west and east of a point.
fn span_x(spec: &WorldSpec, x: f32, z: f32) -> Option<(f32, f32)> {
    let mut lo = f32::MIN;
    let mut hi = f32::MAX;
    for w in spec.static_boxes.iter().filter(|w| is_wall(w)) {
        if (w.center.z - z).abs() > w.half_extents.z {
            continue;
        }
        if w.center.x < x {
            lo = lo.max(w.center.x + w.half_extents.x);
        } else {
            hi = hi.min(w.center.x - w.half_extents.x);
        }
    }
    (lo > f32::MIN && hi < f32::MAX).then_some((lo, hi))
}

/// Sagging wires with rags across the streets, all above the camera.
fn street_wires(b: &mut Builder, spec: &WorldSpec, reach: &Reach) {
    b.tall = true;
    for zone in &spec.zones {
        let mut z = zone.bounds_min.z + 2.4;
        while z < zone.bounds_max.z - 1.5 {
            let zz = z + b.range(-0.7, 0.7);
            let skew = b.range(-1.2, 1.2);
            z += b.range(3.6, 5.4);
            let Some((x0, x1)) = span_x(spec, 0.0, zz) else {
                continue;
            };
            // Not under the tent roof, and only where there is a street below.
            let tent = spec
                .static_boxes
                .iter()
                .any(|x| x.material_id == 21 && (x.center.z - zz).abs() < x.half_extents.z + 0.8);
            if tent || x1 - x0 < 3.0 || !reach.at((x0 + x1) * 0.5, zz) {
                continue;
            }
            let y = b.range(5.5, 6.3);
            let sag = 0.05 * (x1 - x0);
            let a = Vec3::new(x0 + 0.2, y, zz - skew);
            let c = Vec3::new(x1 - 0.2, y + b.range(-0.4, 0.4), zz + skew);
            b.wire(a, c, sag, 0.012);
            if b.chance(0.65) {
                let n = 2 + (b.f() * 4.0) as i32;
                for _ in 0..n {
                    let k = b.range(0.12, 0.88);
                    let hh = b.range(0.16, 0.36);
                    let p = a.lerp(c, k) - Vec3::Y * (sag * 4.0 * k * (1.0 - k) + hh);
                    let turn = Quat::from_rotation_y(-(c.z - a.z).atan2(c.x - a.x))
                        * Quat::from_rotation_z(b.range(-0.10, 0.10));
                    let half = Vec3::new(b.range(0.12, 0.30), hh, 0.010);
                    b.put(Shape::Cube, Surface::Cloth, 0.24, p, half, turn);
                }
            }
        }
    }
    b.tall = false;
}

/// Dead towers and roofs beyond the walls, and dark ground under them.
fn skyline(b: &mut Builder, spec: &WorldSpec) {
    let Some(slab) = spec
        .static_boxes
        .iter()
        .filter(|x| x.collidable && x.center.y + x.half_extents.y < 0.2)
        .max_by(|p, q| {
            let area = |x: &StaticBoxSpec| x.half_extents.x * x.half_extents.z;
            area(p).total_cmp(&area(q))
        })
    else {
        return;
    };
    let (c, h) = (slab.center, slab.half_extents);
    b.cube(
        Surface::Skyline,
        0.16,
        Vec3::new(c.x, -0.62, c.z),
        Vec3::new(h.x + 70.0, 0.1, h.z + 70.0),
    );
    b.tall = true;
    for ring in 0..2 {
        let gap = if ring == 0 { 11.0 } else { 26.0 };
        let (rx, rz) = (h.x + gap, h.z + gap);
        let count = if ring == 0 { 34 } else { 40 };
        for i in 0..count {
            // Walk around the rectangle so every side gets its share.
            let t = (i as f32 + b.range(0.1, 0.9)) / count as f32 * (2.0 * (rx + rz) * 2.0);
            let (x, z) = if t < 2.0 * rx {
                (t - rx, -rz)
            } else if t < 2.0 * rx + 2.0 * rz {
                (rx, t - 2.0 * rx - rz)
            } else if t < 4.0 * rx + 2.0 * rz {
                (t - 3.0 * rx - 2.0 * rz, rz)
            } else {
                (-rx, t - 4.0 * rx - 3.0 * rz)
            };
            let tower = b.chance(0.28);
            let hw = if tower {
                b.range(1.1, 2.1)
            } else {
                b.range(2.4, 4.6)
            };
            let hh = if tower {
                b.range(6.5, 11.5)
            } else {
                b.range(3.4, 6.2)
            } + ring as f32 * 1.6;
            let p = Vec3::new(c.x + x, 0.0, c.z + z);
            let turn = Quat::from_rotation_y(b.range(-0.35, 0.35));
            let tone = b.range(0.18, 0.30);
            b.put(
                Shape::Cube,
                Surface::Skyline,
                tone,
                p + Vec3::Y * hh,
                Vec3::new(hw, hh, hw),
                turn,
            );
            let rise = if tower {
                hw * b.range(1.6, 2.8)
            } else {
                hw * 0.55
            };
            if tower && b.chance(0.35) {
                // Broken crown.
                for k in 0..3 {
                    let o = turn * Vec3::new((k as f32 - 1.0) * hw * 0.66, 0.0, 0.0);
                    let r = b.range(0.4, 1.8);
                    b.put(
                        Shape::Cube,
                        Surface::Skyline,
                        tone,
                        p + o + Vec3::Y * (hh * 2.0 + r * 0.5),
                        Vec3::new(hw * 0.3, r, hw * 0.9),
                        turn,
                    );
                }
            } else {
                b.put(
                    Shape::Gable,
                    Surface::Skyline,
                    tone,
                    p + Vec3::Y * (hh * 2.0 + rise * 0.5),
                    Vec3::new(hw * 1.08, rise * 0.5, hw * 1.08),
                    turn,
                );
            }
        }
    }
    b.tall = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn level_path(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../games/unquenched/worlds/{name}.ron"))
    }

    fn levels() -> Vec<WorldSpec> {
        [
            "phase0_greybox",
            "stage1_proving_ground",
            "stage2_edgewall_prologue",
            "stage2_edgewall_city",
            "stage2_last_shift",
        ]
        .into_iter()
        .filter(|n| level_path(n).exists())
        .flat_map(|n| {
            let city = WorldSpec::load_ron(&level_path(n)).expect("level loads");
            let abyss = WorldSpec {
                theme: WorldTheme::AncientAbyss,
                ..city.clone()
            };
            [city, abyss]
        })
        .collect()
    }

    fn bounds(p: &Piece) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for i in 0..8 {
            let s = |bit: i32| if i & bit == 0 { -1.0 } else { 1.0 };
            let v = p.model.transform_point3(Vec3::new(s(1), s(2), s(4)));
            lo = lo.min(v);
            hi = hi.max(v);
        }
        (lo, hi)
    }

    /// Every box prefix of the city contract, spread over a wide slab.
    fn contract_level() -> WorldSpec {
        let mut spec = levels().swap_remove(0);
        spec.static_boxes.truncate(1);
        let like = spec.static_boxes[0].clone();
        let mut add = |name: &str, center: Vec3, half_extents: Vec3| {
            spec.static_boxes.push(StaticBoxSpec {
                name: name.into(),
                center,
                half_extents,
                collidable: true,
                mesh_asset: None,
                material_id: 2,
                ..like.clone()
            });
        };
        let big = [
            "block_a",
            "shop_a",
            "office_a",
            "tower_a",
            "garage_a",
            "warehouse_a",
            "school_a",
            "hospital_a",
            "tent_a",
            "underpass_a",
            "house_bell_a",
            "house_hush_a",
            "container_a",
        ];
        let small = [
            "vehicle_tram_a",
            "vehicle_truck_a",
            "vehicle_ambulance_a",
            "vehicle_car_a",
            "vehicle_tractor_a",
            "barrier_a",
            "sandbags_a",
            "tanktrap_a",
            "kiosk_a",
            "tramstop_a",
            "dumpster_a",
            "barrel_ashfield_a",
            "carriage_a",
            "greenhouse_a",
            "fence_a",
        ];
        add(
            "ground_slab",
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(200.0, 0.25, 200.0),
        );
        for (i, name) in big.iter().enumerate() {
            let x = i as f32 * 25.0 - 160.0;
            add(name, Vec3::new(x, 4.0, -60.0), Vec3::new(8.0, 4.0, 5.0));
        }
        for (i, name) in small.iter().enumerate() {
            let x = i as f32 * 12.0 - 90.0;
            add(name, Vec3::new(x, 1.0, 60.0), Vec3::new(1.2, 1.0, 3.0));
        }
        add(
            "wall_north",
            Vec3::new(0.0, 18.0, -120.0),
            Vec3::new(200.0, 18.0, 3.0),
        );
        spec.static_boxes.remove(0);
        spec.player_spawn = Vec3::ZERO;
        spec
    }

    #[test]
    fn every_city_prefix_is_drawn_inside_its_box() {
        let spec = contract_level();
        let scene = build_scenery(&spec);
        assert!(!scene.cutaway);
        assert_eq!(scene.fires.len(), 1);
        let near = |bx: &StaticBoxSpec, p: Vec3, slack: f32| {
            let d = (p - bx.center).abs() - bx.half_extents;
            d.x < slack && d.z < slack
        };
        for bx in spec.static_boxes.iter().filter(|b| b.center.z == 60.0) {
            let own = scene
                .pieces
                .iter()
                .filter(|p| near(bx, p.model.w_axis.truncate(), 0.3));
            assert!(own.count() >= 2, "{} stays a bare box", bx.name);
        }
        for p in &scene.pieces {
            let c = p.model.w_axis.truncate();
            if c.y > 0.35 && c.y < 1.8 && c.x.abs() < 190.0 && c.z.abs() < 115.0 {
                let thin = p.model.x_axis.truncate().length() < 0.1
                    && p.model.z_axis.truncate().length() < 0.1;
                assert!(
                    thin || spec
                        .static_boxes
                        .iter()
                        .any(|b| b.half_extents.y > 0.5 && near(b, c, 0.35)),
                    "{:?} at {c} looks solid but is not",
                    p.surface
                );
            }
        }
    }

    /// Every room of the prologue is found, looks like what it is and changes after the attack.
    #[test]
    fn rooms_of_the_prologue_are_lived_in() {
        let Ok(spec) = WorldSpec::load_ron(&level_path("stage2_last_shift")) else {
            return;
        };
        let scene = build_scenery(&spec);
        let has = |l: Look| scene.rooms.iter().filter(|r| r.look == l).count();
        for look in [
            Look::Cafe,
            Look::Kitchen,
            Look::Store,
            Look::Laundry,
            Look::Tram,
        ] {
            assert_eq!(has(look), 1, "{look:?}");
        }
        assert!(has(Look::Flat) >= 4, "flats");
        let mut owners: Vec<_> = scene
            .rooms
            .iter()
            .filter(|r| r.look == Look::Flat)
            .map(|r| r.owner)
            .collect();
        owners.sort_unstable();
        owners.dedup();
        assert!(owners.len() >= 3, "every flat belongs to somebody else");
        for (i, room) in scene.rooms.iter().enumerate() {
            let inside = |phase: u8| {
                let of = |p: &&Piece| {
                    room.holds(p.model.w_axis.truncate())
                        && p.phase == phase
                        && p.zone < i as u8 + 2
                };
                scene.pieces.iter().filter(of).count()
            };
            assert!(inside(0) >= 20, "{:?} {i} is bare", room.look);
            if matches!(room.look, Look::Cafe | Look::Kitchen | Look::Laundry) {
                assert!(
                    inside(2) > 0,
                    "{:?} looks the same after the attack",
                    room.look
                );
            }
        }
    }

    #[test]
    fn same_level_gives_the_same_scenery() {
        for spec in levels() {
            let (a, b) = (build_scenery(&spec).pieces, build_scenery(&spec).pieces);
            assert!(a.len() > 200, "{} is dressed", spec.name);
            // What counts is how much can be close to the camera, not the size of the map.
            let mut chunks = std::collections::BTreeMap::new();
            for p in &a {
                let c = p.model.w_axis;
                *chunks
                    .entry(((c.x / 28.0).floor() as i32, (c.z / 28.0).floor() as i32))
                    .or_insert(0) += 1;
            }
            let most = chunks.values().copied().max().unwrap_or(0);
            assert!(most < 4500, "{}: {most} pieces in one chunk", spec.name);
            assert_eq!(a.len(), b.len());
            assert!(
                a.iter()
                    .zip(&b)
                    .all(|(x, y)| x.model == y.model && x.seed == y.seed)
            );
        }
    }

    /// Between ankle and head height, decoration may only cling to something solid.
    #[test]
    fn nothing_stands_in_the_way() {
        for spec in levels() {
            let reach = Reach::new(&spec);
            for p in build_scenery(&spec).pieces {
                let (lo, hi) = bounds(&p);
                if lo.y > 1.9 || hi.y < 0.30 {
                    continue;
                }
                let c = (lo + hi) * 0.5;
                let solid = spec.static_boxes.iter().any(|b| {
                    let d = (c - b.center).abs() - b.half_extents;
                    b.collidable && d.x < 0.32 && d.z < 0.32
                });
                assert!(
                    solid || !reach.at(c.x, c.z),
                    "{}: {:?} at {c} blocks the way",
                    spec.name,
                    p.surface
                );
            }
        }
    }

    #[test]
    fn the_whole_route_is_reachable_and_walls_keep_the_outside_out() {
        for spec in levels() {
            let reach = Reach::new(&spec);
            assert!(reach.at(spec.player_spawn.x, spec.player_spawn.z));
            for m in &spec.monsters {
                assert!(
                    reach.at(m.position.x, m.position.z),
                    "{}: {}",
                    spec.name,
                    m.name
                );
            }
            if spec
                .static_boxes
                .iter()
                .any(|b| b.name == "cafe_counter_main")
            {
                // Only a fence that can be broken keeps the cafe from the open city around it.
                continue;
            }
            let open = reach.open.iter().filter(|o| **o).count();
            assert!(open < reach.open.len() * 9 / 10, "{} leaks", spec.name);
        }
    }
}
