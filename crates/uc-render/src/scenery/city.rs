//! Set dressing of the real world: a modern city that has lived with Rifts for fifty years.
//!
//! Same rules as the parent module. Buildings are told by the first word of a box name (see
//! [`Part`]); the long thin walls of the hand-made levels get blocks of flats put on top.

use super::*;
use crate::surfaces::{Part, is_stand_in};

mod cafe;
mod life;
mod props;
mod rooms;

/// Storey height and bay width of a front. `s_facade` in ink_ember.wgsl uses the same grid.
const STOREY: f32 = 2.8;
const BAY: f32 = 2.9;

/// Pictograms of `glyph` in ink_ember.wgsl.
#[derive(Clone, Copy)]
enum Glyph {
    Side = 0,
    Ahead = 1,
    Shelter = 2,
    Danger = 3,
    Claws = 4,
    Tally = 5,
    Paint = 6,
    Manhole = 7,
    Bus = 8,
    Cross = 9,
    Number = 10,
    Hazard = 11,
    /// Handwriting: chalk on a board, or ink on paper when the piece has `ember` -1.
    Squiggles = 13,
    Drill = 14,
    /// Framed drawing. The two below are the same number and pick another drawing by their tail.
    Picture = 15,
    Portrait = 16,
    Family = 17,
}

struct City<'a> {
    b: &'a mut Builder,
    spec: &'a WorldSpec,
    reach: &'a Reach,
    clear: &'a [(Vec3, f32)],
    /// Where utility poles stand, and how high their cables hang.
    poles: Vec<Vec3>,
    fires: Vec<Vec3>,
    rooms: Vec<Room>,
    emitters: Vec<Emitter>,
}

/// True for a map that brings its own city wall and with it its own horizon.
pub(super) fn is_whole_city(spec: &WorldSpec) -> bool {
    spec.static_boxes
        .iter()
        .any(|x| Part::of(&x.name) == Some(Part::Wall) && x.half_extents.y > 6.0)
}

pub(super) fn build(
    b: &mut Builder,
    spec: &WorldSpec,
    reach: &Reach,
    clear: &[(Vec3, f32)],
) -> (Vec<Vec3>, Vec<Room>, Vec<Emitter>) {
    let mut c = City {
        b,
        spec,
        reach,
        clear,
        poles: Vec::new(),
        fires: Vec::new(),
        rooms: rooms::rooms(spec),
        emitters: Vec::new(),
    };
    for bx in &spec.static_boxes {
        if Part::of(&bx.name).is_some_and(|p| matches!(p, Part::Carpet | Part::Tramway)) {
            c.street_strip(bx);
            continue;
        }
        if Part::of(&bx.name).is_some_and(|p| p.is_cafe() || p.is_indoor()) {
            continue;
        }
        if bx.name.starts_with("block_under") {
            // Filled ground under rooms upstairs, never seen as a house.
            continue;
        }
        match Part::of(&bx.name).filter(|_| bx.collidable && bx.mesh_asset.is_none()) {
            Some(part) if part.is_building() && bx.half_extents.min_element() > 1.0 => {
                c.building(bx, part);
            }
            Some(Part::Wall) if bx.half_extents.y > 6.0 => c.city_wall(bx),
            Some(Part::Container) => c.container(bx),
            Some(Part::Tent) if bx.half_extents.min_element() > 1.0 => c.field_tent(bx),
            Some(Part::Fence) => c.fence(bx),
            Some(part) if part.is_prop() => c.prop(bx, part),
            Some(Part::Tent | Part::Bridge | Part::Embankment | Part::Rail) => {}
            Some(Part::Wall) if bx.center.y - bx.half_extents.y > 3.0 => {}
            _ if is_wall(bx) => {
                if bx.material_id != 21 {
                    for f in faces(bx) {
                        c.street_front(&f, 1.0);
                    }
                    c.crown(bx);
                }
            }
            _ => c.trim(bx),
        }
    }
    // Gutters and signs of a house next door do not hang in a room that is cut out of it.
    let rooms = &c.rooms;
    c.b.pieces.retain(|p| {
        !rooms
            .iter()
            .any(|r| r.look != Look::Tram && rooms::hangs_in(p, r))
    });
    c.cafe();
    c.furnish();
    c.house_in_room();
    c.life();
    c.villages();
    c.tent();
    c.pendants();
    c.cables();
    c.ground_marks();
    c.horizon();
    (c.fires, c.rooms, c.emitters)
}

/// All four walls of a building box.
fn sides(b: &StaticBoxSpec) -> [Face; 4] {
    let (c, h) = (b.center, b.half_extents);
    [
        (Vec3::X, h.x, h.z),
        (Vec3::NEG_X, h.x, h.z),
        (Vec3::Z, h.z, h.x),
        (Vec3::NEG_Z, h.z, h.x),
    ]
    .map(|(out, thick, half_len)| Face {
        base: Vec3::new(c.x, 0.0, c.z) + out * thick,
        along: Vec3::Y.cross(out),
        out,
        half_len,
        top: c.y + h.y,
        thick: thick * 2.0,
        color: luma(b.base_color),
    })
}

impl City<'_> {
    // ---- small helpers ----

    fn open(&self, f: &Face, s: f32) -> bool {
        let p = f.at(s, 0.0, 0.55);
        self.reach.at(p.x, p.z)
    }

    fn free(&self, p: Vec3, extra: f32) -> bool {
        is_clear(self.clear, p, extra)
    }

    fn glyph(&mut self, surface: Surface, g: Glyph, tone: f32, c: Vec3, half: Vec3, rot: Quat) {
        self.b.put(Shape::Cube, surface, tone, c, half, rot);
        let last = self.b.pieces.last_mut().expect("just added");
        let (n, tail) = match g {
            Glyph::Picture => (15, last.seed * 0.30),
            Glyph::Portrait => (15, 0.36 + last.seed * 0.28),
            Glyph::Family => (15, 0.70 + last.seed * 0.25),
            _ => (g as u32, last.seed * 0.95),
        };
        last.seed = (n as f32 + 0.02 + tail) / 16.0;
    }

    /// Plate with a pictogram, flat on a wall.
    #[allow(clippy::too_many_arguments)]
    fn sign(&mut self, f: &Face, s: f32, y: f32, d: f32, g: Glyph, hw: f32, hh: f32, tone: f32) {
        let (c, rot) = (f.at(s, y, d), f.turn());
        self.glyph(Surface::Sign, g, tone, c, Vec3::new(hw, hh, 0.012), rot);
    }

    /// Paint, chalk or scars on a wall.
    #[allow(clippy::too_many_arguments)]
    fn mark(&mut self, f: &Face, s: f32, y: f32, g: Glyph, hw: f32, hh: f32, tone: f32) {
        let (c, rot) = (f.at(s, y, 0.004), f.turn());
        self.glyph(Surface::Mark, g, tone, c, Vec3::new(hw, hh, 0.004), rot);
    }

    /// Evacuation arrow that really points along the way out.
    fn arrow(&mut self, f: &Face, s: f32, y: f32, size: f32, plate: bool) {
        let goal = self
            .spec
            .extraction_gate
            .as_ref()
            .map_or(f.base - Vec3::Z * 50.0, |g| g.position);
        let along = (goal - f.at(s, 0.0, 0.0)).dot(f.along);
        let turn = if along >= 0.0 {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_z(std::f32::consts::PI)
        };
        let half = Vec3::new(size * 1.45, size, if plate { 0.012 } else { 0.004 });
        let (surface, tone, d) = if plate {
            (Surface::Sign, 0.62, 0.02)
        } else {
            (Surface::Mark, 0.72, 0.004)
        };
        self.glyph(
            surface,
            Glyph::Side,
            tone,
            f.at(s, y, d),
            half,
            f.turn() * turn,
        );
    }

    fn bolts(&mut self, f: &Face, s: f32, y: f32, hw: f32, hh: f32) {
        for (a, c) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            self.b.cube(
                Surface::Metal,
                0.12,
                f.at(s + a * (hw - 0.05), y + c * (hh - 0.05), 0.045),
                f.half(0.016, 0.016, 0.012),
            );
        }
    }

    /// Cold bulkhead lamp in a wire cage. Glows, but lights nothing.
    fn bulkhead(&mut self, f: &Face, s: f32, y: f32) {
        self.b.cube(
            Surface::Metal,
            0.14,
            f.at(s, y, 0.03),
            f.half(0.15, 0.10, 0.03),
        );
        self.b.cube(
            Surface::Lamp,
            0.34,
            f.at(s, y, 0.08),
            f.half(0.10, 0.055, 0.03),
        );
        for k in [-0.06, 0.0, 0.06] {
            self.b.cube(
                Surface::Metal,
                0.12,
                f.at(s + k, y, 0.115),
                f.half(0.006, 0.07, 0.006),
            );
        }
    }

    // ---- street level ----

    /// Pavement, shop fronts, doors and the scars of old attacks along one wall.
    /// `trade` is how likely a bay is a shop and not a plain wall.
    fn street_front(&mut self, f: &Face, trade: f32) {
        self.pavement(f);
        let bays = (f.half_len * 2.0 / 3.6).floor().max(1.0) as i32;
        let bay = f.half_len * 2.0 / bays as f32;
        let mut last = 9;
        for i in 0..bays {
            let s = -f.half_len + (i as f32 + 0.5) * bay;
            let p = f.at(s, 0.0, 0.0);
            let near = [-1.0, -0.5, 0.0, 0.5, 1.0].map(|k| self.open(f, s + k * bay * 0.45));
            if !near.iter().any(|o| *o) {
                continue;
            }
            let whole = near.iter().all(|o| *o) && bay > 2.2 && self.free(p, 0.4);
            if !whole {
                continue;
            }
            let mut pick = (self.b.f() * 6.0) as i32;
            if pick == last {
                pick = (pick + 1) % 6;
            }
            last = pick;
            if self.b.f() > trade {
                pick = 3 + pick % 3;
            }
            match pick {
                0 | 1 if f.top > 3.1 => self.shutter_shop(f, s, bay),
                2 => self.window_shop(f, s, bay),
                3 => self.steel_door(f, s),
                4 => self.services(f, s, bay),
                _ => self.repaired_wall(f, s, bay),
            }
        }
        // Utility poles stand right against the wall, out of everyone's way.
        let n = (f.half_len * 2.0 / 9.5).round().max(1.0) as i32;
        for i in 0..n {
            let step = f.half_len * 2.0 / n as f32;
            let s = -f.half_len + (i as f32 + 0.5) * step + bay * 0.5;
            let p = f.at(s, 0.0, 0.15);
            if f.half_len > 4.0
                && s < f.half_len - 0.5
                && self.open(f, s)
                && self.free(p, 0.2)
                && self
                    .poles
                    .iter()
                    .all(|q| (Vec3::new(q.x, 0.0, q.z) - p).length() > 7.0)
            {
                self.pole(f, s);
            }
        }
    }

    fn pavement(&mut self, f: &Face) {
        let n = (f.half_len * 2.0 / 2.0).round().max(1.0) as i32;
        let step = f.half_len * 2.0 / n as f32;
        for i in 0..n {
            let s = -f.half_len + (i as f32 + 0.5) * step;
            let far = f.at(s, 0.0, 1.25);
            if !self.open(f, s) || !self.reach.at(far.x, far.z) || !self.free(far, 0.4) {
                continue;
            }
            // Thin enough to walk over without sinking in.
            self.b.cube(
                Surface::Paving,
                0.40,
                f.at(s, 0.008, 0.62),
                f.half(step * 0.5, 0.012, 0.62),
            );
            self.b.cube(
                Surface::Concrete,
                0.46,
                f.at(s, 0.014, 1.29),
                f.half(step * 0.488, 0.022, 0.065),
            );
            if self.b.chance(0.14) {
                let c = f.at(s + 0.3, 0.05, 0.42);
                let r = self.b.range(0.26, 0.33);
                self.b.put(
                    Shape::Cylinder,
                    Surface::Cloth,
                    0.07,
                    c + Vec3::Y * 0.04,
                    Vec3::new(r, 0.09, r),
                    Quat::IDENTITY,
                );
                self.b.put(
                    Shape::Cylinder,
                    Surface::Metal,
                    0.10,
                    c + Vec3::Y * 0.05,
                    Vec3::new(r * 0.52, 0.086, r * 0.52),
                    Quat::IDENTITY,
                );
            } else if self.b.chance(0.16) {
                // Rubbish waiting for a cart that comes when it can. Too low to hide behind.
                for _ in 0..4 {
                    let r = self.b.range(0.10, 0.15);
                    let (ds, d) = (self.b.range(-0.7, 0.7), self.b.range(0.18, 0.55));
                    let rot = tumble(self.b.f() * 6.0, self.b.f() * 0.5, self.b.f() * 0.5);
                    let (sheet, tone) = if self.b.chance(0.6) {
                        (Surface::Cloth, 0.09)
                    } else {
                        (Surface::Timber, 0.32)
                    };
                    self.b.put(
                        Shape::Cube,
                        sheet,
                        tone,
                        f.at(s + ds, r * 0.8 + 0.02, d),
                        Vec3::new(r * 1.4, r * 0.8, r),
                        rot,
                    );
                }
            } else if self.b.chance(0.5) {
                for _ in 0..3 {
                    let r = self.b.range(0.02, 0.07);
                    let (ds, d) = (self.b.range(-0.9, 0.9), self.b.range(0.08, 0.35));
                    let rot = tumble(self.b.f() * 6.0, self.b.f() * 0.6, self.b.f() * 0.6);
                    self.b.put(
                        Shape::Cube,
                        Surface::Rubble,
                        f.color,
                        f.at(s + ds, r * 0.6 + 0.02, d),
                        Vec3::new(r * 1.4, r * 0.7, r),
                        rot,
                    );
                }
            }
        }
    }

    /// Roller shutter with its box, rails and an awning over it.
    fn shutter_shop(&mut self, f: &Face, s: f32, bay: f32) {
        let hw = (bay * 0.5 - 0.35).clamp(0.9, 1.5);
        let h = 2.45;
        self.b.cube(
            Surface::Shutter,
            0.36,
            f.at(s, h * 0.5, 0.012),
            f.half(hw, h * 0.5, 0.018),
        );
        for side in [-1.0, 1.0] {
            self.b.cube(
                Surface::Metal,
                0.17,
                f.at(s + side * (hw + 0.05), h * 0.5, 0.04),
                f.half(0.055, h * 0.5, 0.05),
            );
        }
        self.b.cube(
            Surface::Metal,
            0.24,
            f.at(s, h + 0.15, 0.09),
            f.half(hw + 0.12, 0.17, 0.11),
        );
        match (self.b.f() * 5.0) as i32 {
            0 => self.mark(f, s, 1.35, Glyph::Claws, hw * 0.62, 0.75, 0.2),
            1 => self.mark(f, s, 1.35, Glyph::Number, 0.42, 0.42, 0.72),
            2 => {
                // Bar across, padlocked.
                self.b.cube(
                    Surface::Metal,
                    0.13,
                    f.at(s, 1.05, 0.075),
                    f.half(hw + 0.1, 0.045, 0.025),
                );
                self.b.cube(
                    Surface::Metal,
                    0.30,
                    f.at(s + 0.1, 0.96, 0.11),
                    f.half(0.05, 0.06, 0.02),
                );
            }
            _ => {}
        }
        if self.b.chance(0.72) {
            self.awning(f, s, hw + 0.25, h + 0.42);
        } else if f.top > h + 1.1 {
            let g = if self.b.chance(0.5) {
                Glyph::Bus
            } else {
                Glyph::Shelter
            };
            self.sign(f, s, h + 0.68, 0.05, g, 0.34, 0.30, 0.55);
        }
    }

    fn awning(&mut self, f: &Face, s: f32, hw: f32, y: f32) {
        if y + 0.1 > f.top {
            return;
        }
        let depth = self.b.range(0.85, 1.15);
        let drop = 0.34;
        let tilt = Quat::from_rotation_x((drop / depth).atan());
        let sheet = if self.b.chance(0.4) {
            Surface::Corrugated
        } else {
            Surface::Cloth
        };
        let tone = self.b.range(0.22, 0.42);
        let half = Vec3::new(hw, 0.015, (depth * depth + drop * drop).sqrt() * 0.5);
        let c = f.at(s, y - drop * 0.5, depth * 0.5);
        self.b
            .put(Shape::Cube, sheet, tone, c, half, f.turn() * tilt);
        if sheet == Surface::Cloth {
            // Torn valance.
            let n = (hw * 2.0 / 0.32) as i32;
            for i in 0..n {
                if self.b.chance(0.2) {
                    continue;
                }
                let x = s - hw + (i as f32 + 0.5) * 2.0 * hw / n as f32;
                let len = self.b.range(0.06, 0.13);
                self.b.cube(
                    Surface::Cloth,
                    tone * 0.9,
                    f.at(x, y - drop - len, depth),
                    f.half(hw / n as f32 * 0.94, len, 0.006),
                );
            }
        }
        for side in [-1.0, 1.0] {
            let x = s + side * (hw - 0.05);
            let (a, c) = (
                f.at(x, y - 0.62, 0.02),
                f.at(x, y - drop - 0.02, depth - 0.03),
            );
            self.b.bar(Surface::Metal, 0.14, a, c, 0.014);
        }
    }

    /// Shop window behind a welded grille.
    fn window_shop(&mut self, f: &Face, s: f32, bay: f32) {
        let hw = (bay * 0.5 - 0.45).clamp(0.7, 1.35);
        let (hh, y) = (0.72, 1.55);
        self.b
            .cube(Surface::Pane, 0.5, f.at(s, y, 0.004), f.half(hw, hh, 0.012));
        for (ds, dy, w, h) in [
            (0.0, hh + 0.05, hw + 0.1, 0.06),
            (0.0, -hh - 0.06, hw + 0.16, 0.07),
            (hw + 0.05, 0.0, 0.055, hh),
            (-hw - 0.05, 0.0, 0.055, hh),
        ] {
            self.b.cube(
                Surface::Metal,
                0.26,
                f.at(s + ds, y + dy, 0.045),
                f.half(w, h, 0.05),
            );
        }
        // Bars welded from whatever was at hand: uneven gaps, one long diagonal.
        let n = (hw * 2.0 / 0.2) as i32;
        for i in 0..n {
            let x = s - hw + (i as f32 + 0.5) * 2.0 * hw / n as f32 + self.b.range(-0.02, 0.02);
            self.b.cube(
                Surface::Metal,
                0.13,
                f.at(x, y, 0.105),
                f.half(0.011, hh, 0.011),
            );
        }
        let (a, c) = (
            f.at(s - hw, y - hh * 0.8, 0.12),
            f.at(s + hw, y + hh * 0.7, 0.12),
        );
        self.b.bar(Surface::Metal, 0.15, a, c, 0.018);
        if self.b.chance(0.45) {
            for k in 0..3 {
                let tilt = self.b.range(-0.12, 0.12);
                let c = f.at(s, y - 0.4 + k as f32 * 0.4, 0.09);
                let rot = f.turn() * Quat::from_rotation_z(tilt);
                self.b.put(
                    Shape::Cube,
                    Surface::Timber,
                    0.30,
                    c,
                    Vec3::new(hw + 0.08, 0.10, 0.014),
                    rot,
                );
            }
        }
        if self.b.chance(0.6) {
            self.awning(f, s, hw + 0.35, y + hh + 0.62);
        } else {
            self.bulkhead(f, s, y + hh + 0.34);
        }
    }

    fn steel_door(&mut self, f: &Face, s: f32) {
        let (hw, h) = (0.52, 2.12);
        self.b.cube(
            Surface::SteelDoor,
            0.34,
            f.at(s, h * 0.5, 0.02),
            f.half(hw, h * 0.5, 0.025),
        );
        for side in [-1.0, 1.0] {
            self.b.cube(
                Surface::Concrete,
                f.color * 1.2,
                f.at(s + side * (hw + 0.09), h * 0.5, 0.03),
                f.half(0.09, h * 0.5 + 0.02, 0.05),
            );
            for y in [0.72, 1.45] {
                self.b.cube(
                    Surface::Metal,
                    0.14,
                    f.at(s + side * (hw + 0.02), y, 0.08),
                    f.half(0.05, 0.10, 0.035),
                );
            }
        }
        self.b.cube(
            Surface::Concrete,
            f.color * 1.2,
            f.at(s, h + 0.12, 0.04),
            f.half(hw + 0.2, 0.11, 0.07),
        );
        for y in [0.72, 1.45] {
            self.b.cube(
                Surface::Metal,
                0.18,
                f.at(s, y, 0.10),
                f.half(hw + 0.10, 0.05, 0.022),
            );
        }
        self.bulkhead(f, s, h + 0.42);
        // Shelter doors carry the running figure, a number and an arrow to the next one.
        if self.b.chance(0.6) {
            self.sign(
                f,
                s + hw + 0.55,
                1.95,
                0.02,
                Glyph::Shelter,
                0.24,
                0.28,
                0.66,
            );
            self.arrow(f, s + hw + 0.55, 1.48, 0.13, true);
        } else {
            self.mark(f, s - hw - 0.50, 1.6, Glyph::Number, 0.24, 0.24, 0.72);
        }
        if self.b.chance(0.5) {
            self.mark(f, s - hw - 0.62, 1.05, Glyph::Tally, 0.42, 0.17, 0.75);
        }
    }

    /// Drain pipe, cable conduit, meter boxes and a window unit.
    fn services(&mut self, f: &Face, s: f32, bay: f32) {
        let x = s - bay * 0.28;
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.26,
            f.at(x, f.top * 0.5, 0.075),
            Vec3::new(0.055, f.top * 0.5 - 0.04, 0.055),
            Quat::IDENTITY,
        );
        let mut y = 0.7;
        while y < f.top - 0.3 {
            self.b.cube(
                Surface::Metal,
                0.17,
                f.at(x, y, 0.06),
                f.half(0.085, 0.025, 0.07),
            );
            y += 1.5;
        }
        for (dx, y, w, h) in [(0.25, 1.45, 0.24, 0.34), (0.75, 1.35, 0.17, 0.22)] {
            self.b.cube(
                Surface::Metal,
                0.31,
                f.at(s + dx, y, 0.08),
                f.half(w, h, 0.09),
            );
            self.b.bar(
                Surface::Metal,
                0.13,
                f.at(s + dx, y + h, 0.04),
                f.at(s + dx, f.top - 0.05, 0.04),
                0.014,
            );
        }
        self.sign(f, s + 0.25, 1.5, 0.185, Glyph::Danger, 0.13, 0.12, 0.6);
        if f.top > 3.4 {
            self.air_unit(f, s + 0.55, f.top - 0.75, 0.0);
        }
    }

    fn air_unit(&mut self, f: &Face, s: f32, y: f32, d: f32) {
        self.b.cube(
            Surface::Metal,
            0.44,
            f.at(s, y, d + 0.21),
            f.half(0.38, 0.27, 0.15),
        );
        let rot = f.turn() * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.09,
            f.at(s - 0.08, y, d + 0.365),
            Vec3::new(0.20, 0.008, 0.20),
            rot,
        );
        self.b.cube(
            Surface::Metal,
            0.13,
            f.at(s, y - 0.30, d + 0.18),
            f.half(0.30, 0.02, 0.18),
        );
    }

    /// Claw marks, the plates bolted over older ones, chalk counts and evacuation arrows.
    fn repaired_wall(&mut self, f: &Face, s: f32, bay: f32) {
        let y = self.b.range(1.35, 1.8);
        self.mark(f, s - bay * 0.2, y, Glyph::Claws, 0.55, 0.85, 0.2);
        let n = 1 + (self.b.f() * 2.5) as i32;
        for _ in 0..n {
            let (hw, hh) = (self.b.range(0.25, 0.5), self.b.range(0.2, 0.42));
            let (x, py) = (s + self.b.range(-0.1, bay * 0.3), self.b.range(0.6, 2.4));
            let tone = self.b.range(0.24, 0.42);
            let sheet = if self.b.chance(0.35) {
                Surface::Corrugated
            } else {
                Surface::Metal
            };
            self.b
                .cube(sheet, tone, f.at(x, py, 0.018), f.half(hw, hh, 0.018));
            self.bolts(f, x, py, hw, hh);
        }
        if self.b.chance(0.6) {
            self.arrow(f, s, 2.75f32.min(f.top - 0.4), 0.26, false);
        }
        if self.b.chance(0.5) {
            self.mark(f, s + bay * 0.26, 1.3, Glyph::Tally, 0.45, 0.18, 0.75);
        }
    }

    /// Concrete pole with a transformer, loudspeakers, a street lamp or a warning beacon.
    fn pole(&mut self, f: &Face, s: f32) {
        let h = self.b.range(7.4, 8.4);
        let base = f.at(s, 0.0, 0.15);
        self.b.put(
            Shape::Cylinder,
            Surface::Concrete,
            0.30,
            base + Vec3::Y * 1.6,
            Vec3::new(0.115, 1.6, 0.115),
            Quat::IDENTITY,
        );
        self.b.tall = true;
        self.b.put(
            Shape::Cylinder,
            Surface::Concrete,
            0.30,
            base + Vec3::Y * (3.2 + (h - 3.2) * 0.5),
            Vec3::new(0.095, (h - 3.2) * 0.5, 0.095),
            Quat::IDENTITY,
        );
        for (y, w) in [(h - 0.35, 0.85), (h - 0.95, 0.62)] {
            self.b.cube(
                Surface::Metal,
                0.17,
                f.at(s, y, 0.15),
                f.half(w, 0.045, 0.045),
            );
            for k in [-0.9, -0.45, 0.45, 0.9] {
                self.b.cube(
                    Surface::Paving,
                    0.55,
                    f.at(s + k * w, y + 0.10, 0.15),
                    f.half(0.028, 0.06, 0.028),
                );
            }
        }
        if self.b.chance(0.5) {
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                0.28,
                f.at(s + 0.36, h - 1.9, 0.2),
                Vec3::new(0.21, 0.42, 0.21),
                Quat::IDENTITY,
            );
        }
        if self.b.chance(0.55) {
            // Loudspeakers looking both ways along the street.
            for side in [-1.0, 1.0] {
                let rot = f.turn() * Quat::from_rotation_z(side * std::f32::consts::FRAC_PI_2);
                for (k, r) in [(0.18, 0.07), (0.34, 0.13), (0.48, 0.19)] {
                    self.b.put(
                        Shape::Cylinder,
                        Surface::Metal,
                        0.24,
                        f.at(s + side * k, h - 2.6, 0.22),
                        Vec3::new(r, 0.075, r),
                        rot,
                    );
                }
            }
        }
        if self.b.chance(0.42) {
            self.beacon(base + Vec3::Y * h, 0.13);
        }
        // Street lamp on an arm over the pavement: cold glass, no light of its own.
        let (a, c) = (f.at(s, h - 1.4, 0.15), f.at(s, h - 1.15, 1.45));
        self.b.bar(Surface::Metal, 0.18, a, c, 0.03);
        self.b.cube(
            Surface::Metal,
            0.20,
            c + f.out * 0.2,
            f.half(0.13, 0.05, 0.30),
        );
        let glass = if self.b.chance(0.5) {
            Surface::Lamp
        } else {
            Surface::Pane
        };
        self.b.cube(
            glass,
            0.40,
            c + f.out * 0.2 - Vec3::Y * 0.06,
            f.half(0.09, 0.02, 0.22),
        );
        self.b.tall = false;
        match (self.b.f() * 4.0) as i32 {
            0 => self.sign(f, s, 2.55, 0.28, Glyph::Bus, 0.24, 0.24, 0.6),
            1 => self.arrow_at(f, s, 2.5),
            2 => self.sign(f, s, 2.6, 0.28, Glyph::Danger, 0.26, 0.24, 0.6),
            _ => {}
        }
        self.poles.push(base + Vec3::Y * (h - 0.25));
    }

    fn arrow_at(&mut self, f: &Face, s: f32, y: f32) {
        let mut front = *f;
        front.base += f.out * 0.26;
        self.arrow(&front, s, y, 0.17, true);
    }

    /// Turning amber warning lamp. The shader does the turning.
    fn beacon(&mut self, foot: Vec3, r: f32) {
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.14,
            foot + Vec3::Y * 0.05,
            Vec3::new(r * 1.25, 0.06, r * 1.25),
            Quat::IDENTITY,
        );
        self.b.put(
            Shape::Cylinder,
            Surface::Beacon,
            0.5,
            foot + Vec3::Y * (0.11 + r),
            Vec3::new(r, r, r),
            Quat::IDENTITY,
        );
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.14,
            foot + Vec3::Y * (0.13 + r * 2.0),
            Vec3::new(r * 1.05, 0.02, r * 1.05),
            Quat::IDENTITY,
        );
    }

    // ---- above the street ----

    /// Flats on walls that border the outside, wire and spikes on walls between two yards.
    fn crown(&mut self, bx: &StaticBoxSpec) {
        let [fa, fb] = faces(bx);
        let len = fa.half_len * 2.0;
        let n = (len / 7.5).round().max(1.0) as i32;
        let seg = len / n as f32;
        for i in 0..n {
            let s = -fa.half_len + (i as f32 + 0.5) * seg;
            let reach = self.reach;
            let visible = |f: &Face, s: f32| {
                (-2..=2).any(|k| {
                    let p = f.at(s + k as f32 * seg * 0.22, 0.0, 0.6);
                    reach.at(p.x, p.z)
                })
            };
            let (street, s) = match (visible(&fa, s), visible(&fb, -s)) {
                (true, false) => (fa, s),
                (false, true) => (fb, -s),
                _ => {
                    self.wire_top(&fa, s, seg);
                    continue;
                }
            };
            let depth = [6.5f32, 4.5, 2.8, 1.8].into_iter().find(|d| {
                let p0 = street.at(s - seg * 0.5, 0.0, -street.thick - 0.1);
                let p1 = street.at(s + seg * 0.5, 0.0, -street.thick - d);
                !reach.any_in(p0.min(p1), p0.max(p1))
            });
            match depth {
                Some(d) => self.flats(&street, s, seg, d),
                None => self.wire_top(&street, s, seg),
            }
        }
    }

    /// Coping, slanted posts with three wires, spikes and patches of sheet iron.
    fn wire_top(&mut self, f: &Face, s: f32, seg: f32) {
        let t = f.thick * 0.5;
        self.b.cube(
            Surface::Concrete,
            f.color * 1.15,
            f.at(s, f.top + 0.06, -t),
            f.half(seg * 0.498, 0.07, t + 0.06),
        );
        self.b.tall = true;
        let n = (seg / 1.8).round().max(1.0) as i32;
        let w = seg / n as f32;
        for i in 0..=n {
            let x = s - seg * 0.5 + i as f32 * w;
            let (a, c) = (f.at(x, f.top + 0.1, -t * 0.4), f.at(x, f.top + 0.85, 0.12));
            self.b.bar(Surface::Metal, 0.15, a, c, 0.025);
        }
        for k in [0.35, 0.65, 0.97] {
            let at = |x: f32| {
                f.at(x, f.top + 0.1, -t * 0.4)
                    .lerp(f.at(x, f.top + 0.85, 0.12), k)
            };
            self.b.bar(
                Surface::Metal,
                0.12,
                at(s - seg * 0.5),
                at(s + seg * 0.5),
                0.010,
            );
        }
        if self.b.chance(0.55) {
            let hw = self.b.range(0.7, 1.4).min(seg * 0.4);
            let x = s + self.b.range(-0.25, 0.25) * seg;
            let up = self.b.range(0.5, 0.9);
            self.b.cube(
                Surface::Corrugated,
                0.30,
                f.at(x, f.top + up - 0.15, -t - 0.02),
                f.half(hw, up, 0.03),
            );
        }
        self.b.tall = false;
    }

    /// A block of flats standing on a street wall.
    fn flats(&mut self, f: &Face, s: f32, seg: f32, depth: f32) {
        let floors = 1 + (self.b.f() * self.b.f() * 5.0 + self.b.f() * 1.6) as i32;
        let h = floors as f32 * STOREY;
        let hs = seg * 0.5 - 0.02;
        let back = f.thick + depth;
        let tone = f.color * self.b.range(0.95, 1.45);
        let broken = floors >= 2 && self.b.chance(0.22);
        self.b.tall = true;
        // Slab between the shops and the flats.
        self.b.cube(
            Surface::Concrete,
            f.color * 1.2,
            f.at(s, f.top + 0.08, (0.14 - back) * 0.5),
            f.half(seg * 0.5, 0.12, (0.14 + back) * 0.5),
        );
        let front = Face {
            base: f.at(s, 0.0, 0.05),
            half_len: hs,
            top: f.top + h,
            thick: back,
            color: tone,
            ..*f
        };
        if broken {
            self.torn_front(&front, f.top, floors, back);
        } else {
            self.b.cube(
                Surface::Facade,
                tone,
                front.at(0.0, f.top + h * 0.5, -back * 0.5),
                front.half(hs, h * 0.5, back * 0.5),
            );
            self.front_life(&front, f.top, floors, 0);
            self.roof(&front, back);
        }
        self.b.tall = false;
    }

    /// Upper floors ripped open: each bay ends at its own height, bars stick out.
    fn torn_front(&mut self, f: &Face, y0: f32, floors: i32, back: f32) {
        let n = (f.half_len * 2.0 / BAY).round().max(1.0) as i32;
        let w = f.half_len * 2.0 / n as f32;
        let peak = self.b.f() * n as f32;
        for i in 0..n {
            let s = -f.half_len + (i as f32 + 0.5) * w;
            let off = ((i as f32 + 0.5 - peak).abs() / n as f32 * floors as f32).round() as i32;
            let k = (floors - off).max(1);
            let h = k as f32 * STOREY;
            self.b.cube(
                Surface::Facade,
                f.color,
                f.at(s, y0 + h * 0.5, -back * 0.5),
                f.half(w * 0.5, h * 0.5, back * 0.5),
            );
            for _ in 0..4 {
                let r = self.b.range(0.14, 0.42);
                let c = f.at(
                    s + self.b.range(-0.45, 0.45) * w,
                    y0 + h + r * 0.4,
                    -self.b.range(0.1, 0.9),
                );
                let rot = tumble(self.b.f() * 6.0, self.b.f() * 0.8, self.b.f() * 0.8);
                self.b.put(
                    Shape::Cube,
                    Surface::Concrete,
                    f.color,
                    c,
                    Vec3::new(r * 1.4, r, r),
                    rot,
                );
            }
            self.rebar(f.at(s, y0 + h, -0.15), f.along * (w * 0.4), 5);
        }
        // Props and a scaffold keep the rest from falling into the street.
        let top = y0 + STOREY * 1.5;
        let m = (f.half_len * 2.0 / 1.9).round().max(1.0) as i32;
        for i in 0..=m {
            let s = -f.half_len + 0.1 + i as f32 * (f.half_len * 2.0 - 0.2) / m as f32;
            for d in [0.12, 0.85] {
                self.b.bar(
                    Surface::Metal,
                    0.20,
                    f.at(s, y0 - 0.4, d),
                    f.at(s, top, d),
                    0.022,
                );
            }
            self.b.bar(
                Surface::Metal,
                0.17,
                f.at(s, y0 - 0.4, 0.0),
                f.at(s, y0 - 0.4, 0.9),
                0.03,
            );
        }
        for y in [y0 + 0.25, y0 + STOREY * 0.9] {
            self.b.cube(
                Surface::Timber,
                0.28,
                f.at(0.0, y, 0.48),
                f.half(f.half_len - 0.05, 0.025, 0.34),
            );
            self.b.bar(
                Surface::Metal,
                0.2,
                f.at(-f.half_len, y + 1.0, 0.85),
                f.at(f.half_len, y + 1.0, 0.85),
                0.018,
            );
        }
        let (a, c) = (
            f.at(-f.half_len + 0.1, y0, 0.87),
            f.at(f.half_len - 0.1, top, 0.87),
        );
        self.b.bar(Surface::Metal, 0.2, a, c, 0.018);
    }

    fn rebar(&mut self, c: Vec3, spread: Vec3, n: i32) {
        for i in 0..n {
            let k = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let a = c + spread * k;
            let up = Vec3::new(
                self.b.range(-0.3, 0.3),
                self.b.range(0.4, 1.1),
                self.b.range(-0.3, 0.3),
            );
            self.b
                .bar(Surface::Metal, 0.12, a - Vec3::Y * 0.1, a + up * 0.6, 0.014);
            self.b.bar(
                Surface::Metal,
                0.12,
                a + up * 0.6,
                a + up + spread * 0.12,
                0.012,
            );
        }
    }

    /// Balconies, laundry, air conditioners, dishes and fire escapes on the window grid.
    /// `first` is the lowest floor that may carry any of it.
    fn front_life(&mut self, f: &Face, y0: f32, floors: i32, first: i32) {
        let n = (f.half_len * 2.0 / BAY).round().max(1.0) as i32;
        let w = f.half_len * 2.0 / n as f32;
        let h = (f.top - y0) / floors as f32;
        let stairs =
            (n >= 2 && floors >= 2 && self.b.chance(0.35)).then(|| (self.b.f() * n as f32) as i32);
        let balcony_bay = (self.b.f() * n as f32) as i32;
        let homely = self.b.range(0.10, 0.34);
        for k in first..floors {
            let y = y0 + k as f32 * h;
            for i in 0..n {
                let s = -f.half_len + (i as f32 + 0.5) * w;
                if stairs == Some(i) {
                    self.fire_escape(f, s, y, h, k % 2 == 0);
                    continue;
                }
                let at = f.at(s, 0.0, 0.5);
                let pole = self
                    .poles
                    .iter()
                    .any(|p| p.y > y - 0.5 && (p.x - at.x).hypot(p.z - at.z) < 1.9);
                if pole {
                    continue;
                }
                let r = self.b.f();
                if i == balcony_bay && self.b.chance(0.85) || r < homely * 0.5 {
                    self.balcony(f, s, y, w);
                } else if r < homely * 1.3 {
                    self.air_unit(f, s + w * 0.5 - 0.55, y + 0.45, 0.0);
                } else if r < homely * 1.5 {
                    self.dish(f, s + w * 0.42, y + h * 0.62);
                } else if r < homely * 1.9 {
                    self.flower_box(f, s, y + h * 0.5 - 0.62);
                }
            }
        }
        // Down pipe at one end.
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.24,
            f.at(-f.half_len + 0.16, (y0 + f.top) * 0.5, 0.07),
            Vec3::new(0.05, (f.top - y0) * 0.5, 0.05),
            Quat::IDENTITY,
        );
    }

    fn balcony(&mut self, f: &Face, s: f32, y: f32, w: f32) {
        let hw = (w * 0.5 - 0.12).min(1.35);
        let d = 0.95;
        self.b.cube(
            Surface::Concrete,
            f.color * 0.95,
            f.at(s, y + 0.05, d * 0.5),
            f.half(hw, 0.07, d * 0.5),
        );
        let turn = f.turn();
        if self.b.chance(0.45) {
            // Closed in with whatever sheet was left over.
            let sheet = if self.b.chance(0.5) {
                Surface::Corrugated
            } else {
                Surface::Metal
            };
            let tone = self.b.range(0.24, 0.42);
            self.b
                .cube(sheet, tone, f.at(s, y + 0.56, d), f.half(hw, 0.46, 0.015));
        } else {
            let c = f.at(s, y + 0.58, d - 0.02);
            self.b.put(
                Shape::Cube,
                Surface::Mesh,
                0.17,
                c,
                Vec3::new(hw, 0.46, 0.006),
                turn,
            );
            self.b.pieces.last_mut().expect("railing").seed = 0.8;
            self.b.cube(
                Surface::Metal,
                0.17,
                f.at(s, y + 1.05, d - 0.02),
                f.half(hw, 0.025, 0.025),
            );
        }
        for side in [-1.0, 1.0] {
            self.b.cube(
                Surface::Metal,
                0.18,
                f.at(s + side * (hw - 0.02), y + 0.58, d * 0.5),
                f.half(0.012, 0.44, d * 0.5),
            );
        }
        if self.b.chance(0.6) {
            // Washing line across the opening.
            let ly = y + 1.9;
            for side in [-1.0, 1.0] {
                let x = s + side * (hw - 0.05);
                self.b.bar(
                    Surface::Metal,
                    0.15,
                    f.at(x, y + 0.1, d - 0.05),
                    f.at(x, ly, d - 0.05),
                    0.014,
                );
            }
            let (a, c) = (f.at(s - hw, ly, d - 0.05), f.at(s + hw, ly, d - 0.05));
            self.b.bar(Surface::Metal, 0.2, a, c, 0.006);
            let mut x = s - hw + 0.2;
            while x < s + hw - 0.25 {
                let (cw, ch) = (self.b.range(0.13, 0.27), self.b.range(0.2, 0.42));
                let tone = self.b.range(0.24, 0.62);
                self.b.cube(
                    Surface::Cloth,
                    tone,
                    f.at(x + cw, ly - ch, d - 0.05),
                    f.half(cw, ch, 0.008),
                );
                x += cw * 2.0 + self.b.range(0.04, 0.2);
            }
        }
    }

    fn fire_escape(&mut self, f: &Face, s: f32, y: f32, h: f32, left: bool) {
        let hw = 1.15;
        let turn = f.turn();
        self.b.cube(
            Surface::Metal,
            0.17,
            f.at(s, y + 0.05, 0.5),
            f.half(hw, 0.025, 0.48),
        );
        let c = f.at(s, y + 0.55, 0.96);
        self.b.put(
            Shape::Cube,
            Surface::Mesh,
            0.16,
            c,
            Vec3::new(hw, 0.48, 0.006),
            turn,
        );
        self.b.pieces.last_mut().expect("railing").seed = 0.8;
        let dir = if left { 1.0 } else { -1.0 };
        for d in [0.62, 0.9] {
            let a = f.at(s - dir * (hw - 0.1), y + 0.08, d);
            let c = f.at(s + dir * (hw - 0.45), y + h + 0.02, d);
            self.b.bar(Surface::Metal, 0.17, a, c, 0.022);
        }
        for i in 1..7 {
            let k = i as f32 / 7.0;
            let x = s - dir * (hw - 0.1) + dir * (2.0 * hw - 0.55) * k;
            self.b.cube(
                Surface::Metal,
                0.19,
                f.at(x, y + 0.08 + h * k, 0.76),
                f.half(0.10, 0.012, 0.14),
            );
        }
    }

    fn dish(&mut self, f: &Face, s: f32, y: f32) {
        self.b.bar(
            Surface::Metal,
            0.15,
            f.at(s, y - 0.1, 0.0),
            f.at(s, y, 0.28),
            0.015,
        );
        let rot = f.turn() * Quat::from_rotation_y(0.5) * Quat::from_rotation_x(1.15);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.46,
            f.at(s, y + 0.05, 0.34),
            Vec3::new(0.29, 0.022, 0.29),
            rot,
        );
    }

    /// Tins with something green, or once green, in them.
    fn flower_box(&mut self, f: &Face, s: f32, y: f32) {
        self.b.cube(
            Surface::Metal,
            0.24,
            f.at(s, y, 0.14),
            f.half(0.5, 0.08, 0.10),
        );
        for i in 0..14 {
            let x = s - 0.45 + i as f32 * 0.069;
            let len = self.b.range(0.06, 0.13);
            let rot = f.turn()
                * Quat::from_rotation_z(self.b.range(-0.5, 0.5))
                * Quat::from_rotation_y(self.b.range(0.0, 3.0));
            let tone = self.b.range(0.26, 0.44);
            let c = f.at(x, y + 0.07, 0.14) + rot * Vec3::Y * len;
            let half = Vec3::new(0.022, len, 0.005);
            self.b.put(Shape::Cube, Surface::Cloth, tone, c, half, rot);
            if i % 3 == 1 {
                let c = c + rot * Vec3::Y * len;
                self.b.put(
                    Shape::Cylinder,
                    Surface::China,
                    0.80,
                    c,
                    Vec3::new(0.028, 0.012, 0.028),
                    rot,
                );
            }
        }
    }

    /// Lip, lift house, water tank, aerials.
    fn roof(&mut self, f: &Face, back: f32) {
        self.b.cube(
            Surface::Concrete,
            f.color * 0.95,
            f.at(0.0, f.top + 0.14, -back * 0.5),
            f.half(f.half_len + 0.07, 0.18, back * 0.5 + 0.07),
        );
        let spot = |b: &mut Builder, r: f32| {
            let w = (f.half_len - r).max(0.0);
            let d = (back * 0.5 - r).max(0.0);
            f.at(
                b.range(-1.0, 1.0) * w,
                f.top + 0.3,
                -back * 0.5 + b.range(-1.0, 1.0) * d,
            )
        };
        if back > 3.0 && self.b.chance(0.5) {
            let p = spot(self.b, 1.3);
            self.b.cube(
                Surface::Concrete,
                f.color * 0.85,
                p + Vec3::Y * 1.1,
                f.half(1.3, 1.1, 1.0f32.min(back * 0.4)),
            );
        }
        if back > 2.6 && self.b.chance(0.4) {
            let p = spot(self.b, 0.9);
            for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let q = p + Vec3::new(x * 0.55, 0.0, z * 0.55);
                self.b.bar(Surface::Metal, 0.16, q, q + Vec3::Y * 1.2, 0.04);
            }
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                0.28,
                p + Vec3::Y * 1.95,
                Vec3::new(0.8, 0.75, 0.8),
                Quat::IDENTITY,
            );
        }
        for _ in 0..1 + (self.b.f() * 3.0) as i32 {
            let p = spot(self.b, 0.3);
            let h = self.b.range(1.4, 3.6);
            self.b.bar(Surface::Metal, 0.11, p, p + Vec3::Y * h, 0.02);
            for k in 0..3 {
                let w = 0.42 - k as f32 * 0.09;
                let y = Vec3::Y * (h - 0.12 - k as f32 * 0.24);
                self.b.bar(
                    Surface::Metal,
                    0.11,
                    p + y - f.along * w,
                    p + y + f.along * w,
                    0.010,
                );
            }
        }
    }

    // ---- whole buildings ----

    fn building(&mut self, bx: &StaticBoxSpec, part: Part) {
        let bottom = bx.center.y - bx.half_extents.y;
        let height = bx.half_extents.y * 2.0;
        let storey = if matches!(part, Part::Office | Part::Tower) {
            3.3
        } else {
            STOREY
        };
        let floors = (height / storey).round().max(1.0) as i32;
        let all = sides(bx);
        for f in &all {
            let steps = (f.half_len / 1.5).ceil() as i32;
            let seen =
                (-steps..=steps).any(|k| self.open(f, k as f32 / steps as f32 * f.half_len * 0.98));
            if !seen || bottom > 0.5 {
                continue;
            }
            match part {
                Part::Garage | Part::Warehouse => self.depot_front(f, part),
                Part::Shop => {
                    self.street_front(f, 1.0);
                    self.sign_band(f);
                }
                Part::School | Part::Hospital => {
                    self.institution_front(f, part);
                }
                _ => self.street_front(f, 0.30),
            }
            if matches!(
                part,
                Part::Block | Part::Shop | Part::School | Part::Hospital
            ) {
                self.b.tall = true;
                if floors > 1 && matches!(part, Part::Block | Part::Shop) {
                    self.front_life(f, bottom, floors, 1);
                }
                // Spikes above the ground floor: nothing with claws climbs in.
                if height > 4.0 {
                    let y = bottom + storey + 0.02;
                    let rot = f.turn() * Quat::from_rotation_x(0.9);
                    self.b.put(
                        Shape::Cube,
                        Surface::Mesh,
                        0.16,
                        f.at(0.0, y, 0.18),
                        Vec3::new(f.half_len - 0.1, 0.22, 0.004),
                        rot,
                    );
                    self.b.pieces.last_mut().expect("spikes").seed = 0.8;
                }
                self.b.tall = false;
            }
        }
        self.b.tall = true;
        if part == Part::Tower {
            self.dead_top(&all[0]);
        } else if part == Part::Garage || part == Part::Warehouse {
            let f = all[0];
            self.b.cube(
                Surface::Metal,
                0.20,
                f.at(0.0, f.top + 0.05, -f.thick * 0.5),
                f.half(f.half_len + 0.12, 0.08, f.thick * 0.5 + 0.12),
            );
        } else {
            self.roof(&all[0], all[0].thick);
        }
        self.b.tall = false;
    }

    /// Long board above the shops.
    fn sign_band(&mut self, f: &Face) {
        if f.top < 3.6 {
            return;
        }
        let n = (f.half_len * 2.0 / 4.5).round().max(1.0) as i32;
        let w = f.half_len * 2.0 / n as f32;
        for i in 0..n {
            let s = -f.half_len + (i as f32 + 0.5) * w;
            if !self.open(f, s) {
                continue;
            }
            let tone = self.b.range(0.2, 0.5);
            self.b.cube(
                Surface::CarPaint,
                tone,
                f.at(s, 3.35, 0.05),
                f.half(w * 0.46, 0.24, 0.05),
            );
        }
    }

    /// Row of garage doors, or loading bays of a warehouse.
    fn depot_front(&mut self, f: &Face, part: Part) {
        self.pavement(f);
        let (pitch, hw, h) = if part == Part::Garage {
            (3.0f32, 1.2f32, 2.15f32)
        } else {
            (7.0, 1.9, 3.3f32)
        };
        let h = h.min(f.top - 0.25);
        let n = (f.half_len * 2.0 / pitch).floor().max(1.0) as i32;
        let w = f.half_len * 2.0 / n as f32;
        for i in 0..n {
            let s = -f.half_len + (i as f32 + 0.5) * w;
            if !self.open(f, s) || !self.free(f.at(s, 0.0, 0.0), 0.4) {
                continue;
            }
            let tone = self.b.range(0.26, 0.44);
            let hw = hw.min(w * 0.44);
            self.b.cube(
                Surface::Shutter,
                tone,
                f.at(s, h * 0.5, 0.01),
                f.half(hw, h * 0.5, 0.02),
            );
            for side in [-1.0, 1.0] {
                self.b.cube(
                    Surface::Metal,
                    0.17,
                    f.at(s + side * (hw + 0.05), h * 0.5, 0.03),
                    f.half(0.05, h * 0.5, 0.045),
                );
            }
            self.b.cube(
                Surface::Metal,
                0.2,
                f.at(s, h + 0.06, 0.04),
                f.half(hw + 0.1, 0.07, 0.06),
            );
            match (self.b.f() * 4.0) as i32 {
                0 => self.mark(f, s, 1.2, Glyph::Claws, hw * 0.6, 0.7, 0.2),
                1 | 2 => self.mark(f, s, h * 0.62, Glyph::Number, 0.36, 0.36, 0.72),
                _ => {}
            }
            if part == Part::Warehouse {
                self.bulkhead(f, s, h + 0.4);
            }
        }
    }

    fn institution_front(&mut self, f: &Face, part: Part) {
        self.pavement(f);
        if !self.open(f, 0.0) || !self.free(f.at(0.0, 0.0, 0.0), 0.6) {
            return;
        }
        // Main entrance under a slab roof.
        self.steel_door(f, -0.6);
        self.steel_door(f, 0.75);
        self.b.cube(
            Surface::Concrete,
            f.color * 1.1,
            f.at(0.0, 3.0, 0.75),
            f.half(2.1, 0.10, 0.75),
        );
        let g = if part == Part::Hospital {
            Glyph::Cross
        } else {
            Glyph::Shelter
        };
        self.sign(f, 0.0, 3.62, 0.04, g, 0.48, 0.48, 0.66);
        for s in [-f.half_len * 0.6, f.half_len * 0.6] {
            if self.open(f, s) && f.half_len > 5.0 {
                self.arrow(f, s, 2.62, 0.26, false);
                self.mark(f, s + 1.6, 1.5, Glyph::Tally, 0.5, 0.2, 0.75);
            }
        }
    }

    /// The dead tower: broken crown, bare floors and bent bars against the sky.
    fn dead_top(&mut self, f: &Face) {
        let d = f.thick;
        let n = 5;
        for i in 0..n {
            let k = (i as f32 + 0.5) / n as f32;
            let h = (1.0 - k) * self.b.range(5.0, 9.0) + self.b.range(0.4, 1.6);
            let s = -f.half_len + 2.0 * f.half_len * k;
            let deep = d * self.b.range(0.25, 0.5);
            self.b.cube(
                Surface::Office,
                f.color * 0.9,
                f.at(s, f.top + h * 0.5, -deep),
                f.half(f.half_len / n as f32, h * 0.5, deep),
            );
            let mut y = 1.0;
            while y < h + 1.8 {
                self.b.cube(
                    Surface::Concrete,
                    f.color,
                    f.at(s, f.top + y, -d * 0.55),
                    f.half(f.half_len / n as f32 * 1.02, 0.14, d * 0.42),
                );
                y += 3.3;
            }
            for _ in 0..3 {
                let a = f.at(s, f.top + h, -deep * 2.0 * self.b.f());
                let lean = Vec3::new(
                    self.b.range(-1.0, 1.0),
                    self.b.range(1.5, 3.5),
                    self.b.range(-1.0, 1.0),
                );
                self.b.bar(Surface::Metal, 0.10, a, a + lean, 0.07);
            }
        }
        // A dead sign frame still hangs on it.
        self.beacon(f.at(-f.half_len * 0.8, f.top + 9.5, -d * 0.3), 0.35);
        let a = f.at(-f.half_len * 0.8, f.top, -d * 0.3);
        self.b.bar(Surface::Metal, 0.12, a, a + Vec3::Y * 9.5, 0.08);
    }

    /// The Wall: buttresses, walkway, beacons and numbered claw marks.
    fn city_wall(&mut self, bx: &StaticBoxSpec) {
        let color = luma(bx.base_color);
        let beam = bx.center.y - bx.half_extents.y > 1.0;
        for f in faces(bx) {
            let n = (f.half_len * 2.0 / 13.0).round().max(1.0) as i32;
            let w = f.half_len * 2.0 / n as f32;
            let town = (-8..=8).any(|k| {
                let p = f.at(k as f32 / 8.0 * f.half_len * 0.95, 0.0, 0.8);
                self.reach.at(p.x, p.z)
            });
            for i in 0..n {
                let s = -f.half_len + (i as f32 + 0.5) * w;
                if beam {
                    self.b.tall = true;
                    self.beacon(f.at(s, f.top + 0.3, 0.2), 0.45);
                    let y = bx.center.y - bx.half_extents.y;
                    let half = Vec3::new(f.half_len, 0.45, 0.04);
                    self.glyph(
                        Surface::Sign,
                        Glyph::Hazard,
                        0.6,
                        f.at(0.0, y + 0.5, 0.05),
                        half,
                        f.turn(),
                    );
                    self.b.tall = false;
                    continue;
                }
                // Buttresses start above head height, so they never narrow the street.
                self.b.tall = true;
                self.b.cube(
                    Surface::Bulwark,
                    color * 1.05,
                    f.at(s, f.top * 0.5 + 1.7, 0.95),
                    f.half(1.25, f.top * 0.5 - 1.7, 0.95),
                );
                self.b.cube(
                    Surface::Bulwark,
                    color * 1.1,
                    f.at(s, f.top + 0.8, -0.2),
                    f.half(1.5, 1.1, 1.8),
                );
                if i % 2 == 0 {
                    self.beacon(f.at(s, f.top + 1.9, 0.6), 0.45);
                } else {
                    self.floodlight(&f, s, f.top + 1.9, 1.0);
                }
                self.b.tall = false;
                if town {
                    let m = s + w * 0.32;
                    let y = self.b.range(3.0, 9.0).min(f.top - 3.0);
                    let hw = self.b.range(1.6, 2.6);
                    self.mark(&f, m, y, Glyph::Claws, hw, 3.4, 0.2);
                    if self.open(&f, m) {
                        self.mark(&f, m + 2.6, 1.9, Glyph::Number, 0.55, 0.55, 0.72);
                    }
                }
            }
            self.b.tall = true;
            self.b.cube(
                Surface::Concrete,
                color * 1.1,
                f.at(0.0, f.top + 0.12, 0.35),
                f.half(f.half_len, 0.16, 0.9),
            );
            let c = f.at(0.0, f.top + 0.85, 1.2);
            self.b.put(
                Shape::Cube,
                Surface::Mesh,
                0.16,
                c,
                Vec3::new(f.half_len, 0.6, 0.01),
                f.turn(),
            );
            self.b.pieces.last_mut().expect("railing").seed = 0.8;
            self.b.tall = false;
        }
    }

    fn container(&mut self, bx: &StaticBoxSpec) {
        let bottom = bx.center.y - bx.half_extents.y;
        let color = luma(bx.base_color);
        for f in sides(bx) {
            let ends = f.half_len < 1.6;
            for y in [bottom + 0.08, f.top - 0.07] {
                self.b.cube(
                    Surface::Metal,
                    color * 0.8,
                    f.at(0.0, y, 0.0),
                    f.half(f.half_len, 0.08, 0.045),
                );
            }
            for s in [-1.0, 1.0] {
                self.b.cube(
                    Surface::Metal,
                    color * 0.8,
                    f.at(s * (f.half_len - 0.06), (bottom + f.top) * 0.5, 0.0),
                    f.half(0.07, (f.top - bottom) * 0.5, 0.045),
                );
                if ends {
                    for k in [0.28, 0.62] {
                        self.b.cube(
                            Surface::Metal,
                            0.34,
                            f.at(s * f.half_len * k, (bottom + f.top) * 0.5, 0.05),
                            f.half(0.02, (f.top - bottom) * 0.46, 0.02),
                        );
                    }
                }
            }
            if !ends && self.b.chance(0.7) {
                let s = self.b.range(-0.5, 0.5) * f.half_len;
                let y = bottom + (f.top - bottom) * 0.62;
                self.mark(&f, s, y, Glyph::Number, 0.42, 0.42, 0.72);
            }
        }
    }

    /// Gabled white tent of a field hospital.
    fn field_tent(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let along_z = h.z >= h.x;
        let (len, wide) = if along_z { (h.z, h.x) } else { (h.x, h.z) };
        let rise = wide * 0.30;
        let turn = Quat::from_rotation_y(if along_z {
            0.0
        } else {
            std::f32::consts::FRAC_PI_2
        });
        let tone = luma(bx.base_color).max(0.55);
        self.b.put(
            Shape::Gable,
            Surface::Cloth,
            tone,
            Vec3::new(c.x, c.y + h.y + rise, c.z),
            Vec3::new(wide + 0.25, rise, len + 0.15),
            turn,
        );
        for f in sides(bx) {
            let n = (f.half_len * 2.0 / 2.6).round().max(1.0) as i32;
            for i in 0..=n {
                let s = -f.half_len + 0.05 + i as f32 * (f.half_len * 2.0 - 0.1) / n as f32;
                self.b.cube(
                    Surface::Metal,
                    0.26,
                    f.at(s, f.top * 0.5, 0.02),
                    f.half(0.04, f.top * 0.5, 0.04),
                );
            }
            let end = (f.half_len - wide).abs() < 0.01;
            if end {
                // Rolled door flap and the cross above it.
                self.b.cube(
                    Surface::Pane,
                    0.4,
                    f.at(0.0, 1.05, 0.01),
                    f.half(0.75, 1.05, 0.015),
                );
                self.sign(
                    &f,
                    0.0,
                    2.45f32.min(f.top - 0.1),
                    0.05,
                    Glyph::Cross,
                    0.3,
                    0.3,
                    0.7,
                );
            } else {
                for i in 0..n {
                    let s = -f.half_len + (i as f32 + 0.5) * f.half_len * 2.0 / n as f32;
                    self.b.cube(
                        Surface::Pane,
                        0.7,
                        f.at(s, f.top * 0.62, 0.012),
                        f.half(0.5, 0.28, 0.012),
                    );
                }
            }
        }
    }

    fn fence(&mut self, bx: &StaticBoxSpec) {
        let bottom = bx.center.y - bx.half_extents.y;
        let f = faces(bx)[0];
        let mid = -f.thick * 0.5;
        let n = (f.half_len * 2.0 / 2.6).round().max(1.0) as i32;
        for i in 0..=n {
            let s = -f.half_len + i as f32 * f.half_len * 2.0 / n as f32;
            self.b.bar(
                Surface::Metal,
                0.20,
                f.at(s, bottom, mid),
                f.at(s, f.top + 0.25, mid),
                0.03,
            );
            if i < n && self.b.chance(0.28) {
                let w = f.half_len / n as f32;
                let up = (f.top - bottom) * self.b.range(0.3, 0.48);
                let tone = self.b.range(0.22, 0.4);
                self.b.cube(
                    Surface::Corrugated,
                    tone,
                    f.at(s + w, bottom + up, mid),
                    f.half(w * 0.92, up, f.thick * 0.5 + 0.02),
                );
            }
        }
        for y in [bottom + 0.05, f.top] {
            self.b.cube(
                Surface::Metal,
                0.18,
                f.at(0.0, y, mid),
                f.half(f.half_len, 0.025, 0.025),
            );
        }
        for y in [0.10, 0.2] {
            self.b.cube(
                Surface::Metal,
                0.12,
                f.at(0.0, f.top + y, mid),
                f.half(f.half_len, 0.008, 0.008),
            );
        }
    }

    // ---- single boxes of the hand-made levels ----

    fn trim(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let color = luma(bx.base_color);
        let (bottom, top) = (c.y - h.y, c.y + h.y);
        if bx.material_id == 6 {
            if !is_stand_in(&bx.name) {
                self.lamp_head(c, h);
            }
            return;
        }
        if !bx.collidable || bx.mesh_asset.is_some() {
            return;
        }
        if is_screen(bx) {
            self.hoarding(bx);
        } else if bx.name.contains("sandbag") {
            dress_box(self.b, bx, self.spec);
        } else if bx.name.contains("cart") || bx.name.starts_with("car_") {
            if h.x.max(h.z) > 0.92 {
                self.wreck(bx);
            } else {
                self.dumpster(bx);
            }
        } else if bx.material_id == 5 && h.x <= 0.16 && h.y > 1.2 {
            for (y, d) in [(bottom + 0.10, 0.07), (bottom + 0.9, 0.02), (top, 0.03)] {
                self.b.cube(
                    Surface::Metal,
                    color,
                    Vec3::new(c.x, y, c.z),
                    Vec3::new(h.x + d, 0.05, h.z + d),
                );
            }
        } else if bottom > 3.0 && h.x.max(h.z) > 1.5 {
            self.gantry(bx);
        } else if bx.material_id == 3 && bottom < 0.3 && h.y > 1.7 {
            if bx.name.contains("gate_frame") {
                self.gate_post(bx);
            } else {
                self.column(bx);
            }
        } else if bx.material_id == 3 && bottom < 0.3 && h.y > 0.3 {
            self.barrier(bx);
        }
    }

    /// Hood and bracket of a street lamp around its glass.
    fn lamp_head(&mut self, c: Vec3, h: Vec3) {
        let top = c.y + h.y;
        self.b.cube(
            Surface::Metal,
            0.20,
            Vec3::new(c.x, top + 0.05, c.z),
            Vec3::new(h.x + 0.10, 0.06, h.z + 0.10),
        );
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            self.b.cube(
                Surface::Metal,
                0.15,
                Vec3::new(c.x + x * (h.x + 0.02), c.y, c.z + z * (h.z + 0.02)),
                Vec3::new(0.012, h.y, 0.012),
            );
        }
        self.b.cube(
            Surface::Metal,
            0.15,
            Vec3::new(c.x, c.y - h.y, c.z),
            Vec3::new(h.x + 0.035, 0.015, h.z + 0.035),
        );
    }

    /// Sheet-iron screen: steel posts, mesh and wire on top, and an arrow to the open end.
    fn hoarding(&mut self, bx: &StaticBoxSpec) {
        for f in faces(bx) {
            let n = (f.half_len * 2.0 / 1.9).round().max(1.0) as i32;
            let reach = f.half_len - 0.07;
            for i in 0..=n {
                let s = -reach + 2.0 * reach * i as f32 / n as f32;
                self.b.cube(
                    Surface::Metal,
                    0.18,
                    f.at(s, f.top * 0.5, 0.03),
                    f.half(0.05, f.top * 0.5, 0.045),
                );
            }
            for y in [0.35, f.top - 0.3] {
                self.b.cube(
                    Surface::Metal,
                    0.16,
                    f.at(0.0, y, 0.025),
                    f.half(reach, 0.045, 0.03),
                );
            }
            // The free end is the one the hero can walk around.
            let ends = [-1.0f32, 1.0].map(|e| {
                let p = f.at(e * (f.half_len + 0.6), 0.0, 0.3);
                self.reach.at(p.x, p.z)
            });
            let e = if ends[1] { 1.0 } else { -1.0 };
            if ends[0] != ends[1] {
                let turn = if ends[1] { 0.0 } else { std::f32::consts::PI };
                self.glyph(
                    Surface::Mark,
                    Glyph::Side,
                    0.8,
                    f.at(e * f.half_len * 0.35, 1.75, 0.022),
                    Vec3::new(0.62, 0.42, 0.01),
                    f.turn() * Quat::from_rotation_z(turn),
                );
                // Striped edge: here the screen stops.
                self.glyph(
                    Surface::Sign,
                    Glyph::Hazard,
                    0.62,
                    f.at(e * (f.half_len - 0.16), 1.3, 0.085),
                    Vec3::new(0.13, 1.1, 0.01),
                    f.turn(),
                );
            }
            self.mark(&f, -e * f.half_len * 0.5, 1.5, Glyph::Claws, 0.6, 0.8, 0.2);
        }
        let f = faces(bx)[0];
        let mid = -f.thick * 0.5;
        self.b.tall = true;
        let c = f.at(0.0, f.top + 0.36, mid);
        self.b.put(
            Shape::Cube,
            Surface::Mesh,
            0.2,
            c,
            Vec3::new(f.half_len, 0.36, 0.006),
            f.turn(),
        );
        self.b.pieces.last_mut().expect("mesh").seed = 0.2;
        for y in [0.72, 0.9] {
            self.b.cube(
                Surface::Metal,
                0.13,
                f.at(0.0, f.top + y, mid),
                f.half(f.half_len, 0.010, 0.010),
            );
        }
        self.b.tall = false;
    }

    /// Stripped van left where it died.
    fn wreck(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let bottom = c.y - h.y;
        for f in faces(bx) {
            let glass = c.y + h.y * 0.48;
            for (s, w) in [(-0.52, 0.36), (0.30, 0.38)] {
                self.b.cube(
                    Surface::Pane,
                    0.35,
                    f.at(s * f.half_len, glass, 0.003),
                    f.half(w * f.half_len, h.y * 0.27, 0.010),
                );
            }
            self.b.cube(
                Surface::Metal,
                0.14,
                f.at(0.0, bottom + 0.22, 0.01),
                f.half(f.half_len, 0.05, 0.03),
            );
            self.b.cube(
                Surface::Metal,
                0.16,
                f.at(-0.1 * f.half_len, c.y - h.y * 0.05, 0.004),
                f.half(0.012, h.y * 0.75, 0.008),
            );
            let rot = f.turn() * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
            for s in [-0.60, 0.62] {
                let r = 0.29f32.min(h.y * 0.6);
                for (surface, tone, k, d) in [
                    (Surface::Metal, 0.05, 1.22, 0.012),
                    (Surface::Cloth, 0.08, 1.0, 0.05),
                    (Surface::Metal, 0.30, 0.55, 0.065),
                ] {
                    self.b.put(
                        Shape::Cylinder,
                        surface,
                        tone,
                        f.at(s * f.half_len, bottom + r, 0.0),
                        Vec3::new(r * k, d, r * k),
                        rot,
                    );
                }
            }
        }
        // Nose and tail: bumper, dead lamps, windscreen.
        for f in sides(bx)
            .into_iter()
            .filter(|f| f.half_len < h.x.max(h.z) - 0.01)
        {
            self.b.cube(
                Surface::Metal,
                0.17,
                f.at(0.0, bottom + 0.32, 0.03),
                f.half(f.half_len, 0.08, 0.05),
            );
            self.b.cube(
                Surface::Pane,
                0.30,
                f.at(0.0, c.y + h.y * 0.48, 0.003),
                f.half(f.half_len * 0.84, h.y * 0.30, 0.012),
            );
            for s in [-0.74, 0.74] {
                self.b.cube(
                    Surface::Pane,
                    1.2,
                    f.at(s * f.half_len, c.y - h.y * 0.18, 0.006),
                    f.half(0.11, 0.075, 0.02),
                );
            }
        }
        // Roof rack with a tarpaulin.
        let f = faces(bx)[0];
        let mid = -f.thick * 0.5;
        self.b.cube(
            Surface::Cloth,
            0.25,
            f.at(0.1, f.top + 0.07, mid),
            f.half(f.half_len * 0.7, 0.08, f.thick * 0.36),
        );
        for s in [-0.45, 0.15, 0.6] {
            self.b.cube(
                Surface::Metal,
                0.15,
                f.at(s * f.half_len, f.top + 0.16, mid),
                f.half(0.02, 0.012, f.thick * 0.40),
            );
        }
    }

    fn dumpster(&mut self, bx: &StaticBoxSpec) {
        let bottom = bx.center.y - bx.half_extents.y;
        for f in faces(bx) {
            let n = 4;
            for i in 0..=n {
                let s = -f.half_len + 0.04 + i as f32 * (f.half_len * 2.0 - 0.08) / n as f32;
                self.b.cube(
                    Surface::Metal,
                    0.22,
                    f.at(s, (bottom + f.top) * 0.5, 0.02),
                    f.half(0.035, (f.top - bottom) * 0.46, 0.03),
                );
            }
            self.b.cube(
                Surface::Metal,
                0.22,
                f.at(0.0, f.top - 0.06, 0.03),
                f.half(f.half_len + 0.03, 0.05, 0.045),
            );
            self.mark(&f, 0.1, bx.center.y, Glyph::Number, 0.22, 0.22, 0.72);
        }
        let f = faces(bx)[0];
        self.b.cube(
            Surface::Metal,
            0.18,
            f.at(0.0, f.top + 0.03, -f.thick * 0.5),
            f.half(f.half_len + 0.02, 0.03, f.thick * 0.5 + 0.02),
        );
    }

    /// Concrete road block: striped edge, lifting loops, a few sandbags or a drum of fire.
    fn barrier(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let top = c.y + h.y;
        for f in faces(bx) {
            self.glyph(
                Surface::Sign,
                Glyph::Hazard,
                0.60,
                f.at(0.0, top - 0.16, 0.008),
                Vec3::new(f.half_len, 0.13, 0.010),
                f.turn(),
            );
            if h.y > 1.0 {
                self.mark(&f, 0.0, c.y, Glyph::Danger, 0.42, 0.40, 0.72);
            }
            self.b.cube(
                Surface::Concrete,
                luma(bx.base_color),
                f.at(0.0, 0.10, 0.05),
                f.half(f.half_len, 0.10, 0.06),
            );
        }
        if h.x.min(h.z) > 0.6 {
            self.drum_fire(Vec3::new(c.x, top, c.z));
        } else {
            for k in [-0.6, 0.6] {
                let f = faces(bx)[0];
                let a = f.at(k * f.half_len - 0.12, top, -f.thick * 0.5);
                let e = f.at(k * f.half_len + 0.12, top, -f.thick * 0.5);
                let up = Vec3::Y * 0.14;
                self.b.bar(Surface::Metal, 0.14, a, a + up, 0.016);
                self.b.bar(Surface::Metal, 0.14, a + up, e + up, 0.016);
                self.b.bar(Surface::Metal, 0.14, e + up, e, 0.016);
            }
        }
    }

    /// Cut-down oil drum with a fire in it.
    fn drum_fire(&mut self, foot: Vec3) {
        self.b.put(
            Shape::Cylinder,
            Surface::Drum,
            0.20,
            foot + Vec3::Y * 0.36,
            Vec3::new(0.29, 0.36, 0.29),
            Quat::IDENTITY,
        );
        self.b.put(
            Shape::Cylinder,
            Surface::Rubble,
            0.05,
            foot + Vec3::Y * 0.725,
            Vec3::new(0.25, 0.01, 0.25),
            Quat::IDENTITY,
        );
        self.fires.push(foot + Vec3::Y * 0.72);
    }

    /// Pier of a road that was never finished: steel bands, paint, bars on top.
    fn column(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let top = c.y + h.y;
        let color = luma(bx.base_color);
        let grow = |d: f32| Vec3::new(h.x + d, 0.0, h.z + d);
        for y in [0.55, 0.62] {
            self.b.cube(
                Surface::Metal,
                0.16,
                Vec3::new(c.x, top * y, c.z),
                grow(0.022) + Vec3::Y * 0.055,
            );
        }
        for f in sides(bx) {
            self.glyph(
                Surface::Sign,
                Glyph::Hazard,
                0.58,
                f.at(0.0, 0.95, 0.008),
                Vec3::new(f.half_len, 0.20, 0.010),
                f.turn(),
            );
            match (self.b.f() * 4.0) as i32 {
                0 => self.mark(&f, 0.0, 1.9, Glyph::Claws, 0.42, 0.7, 0.2),
                1 => self.mark(&f, 0.0, 1.85, Glyph::Number, 0.42, 0.42, 0.72),
                2 => self.arrow(&f, 0.0, 1.85, 0.27, false),
                _ => self.sign(&f, 0.0, 1.95, 0.02, Glyph::Shelter, 0.28, 0.32, 0.62),
            }
        }
        self.b.tall = true;
        for _ in 0..4 {
            let r = self.b.range(0.14, 0.3);
            let p = Vec3::new(
                c.x + self.b.range(-0.6, 0.6) * h.x,
                top + r * 0.4,
                c.z + self.b.range(-0.6, 0.6) * h.z,
            );
            let rot = tumble(self.b.f() * 6.0, self.b.f() * 0.6, self.b.f() * 0.6);
            self.b.put(
                Shape::Cube,
                Surface::Concrete,
                color,
                p,
                Vec3::new(r * 1.2, r, r),
                rot,
            );
        }
        for z in [-0.6, 0.6] {
            self.rebar(Vec3::new(c.x, top, c.z + z * h.z), Vec3::X * (h.x * 0.8), 4);
        }
        self.b.tall = false;
    }

    /// Frame of the way out: hazard stripes and a beacon on each side.
    fn gate_post(&mut self, bx: &StaticBoxSpec) {
        let top = bx.center.y + bx.half_extents.y;
        for f in sides(bx) {
            self.glyph(
                Surface::Sign,
                Glyph::Hazard,
                0.62,
                f.at(0.0, 1.5, 0.010),
                Vec3::new(f.half_len * 0.55, 1.2, 0.010),
                f.turn(),
            );
        }
        self.beacon(Vec3::new(bx.center.x, top + 0.45, bx.center.z), 0.13);
    }

    /// Checkpoint gantry on top of an opening between two districts.
    fn gantry(&mut self, bx: &StaticBoxSpec) {
        let color = luma(bx.base_color);
        let bottom = bx.center.y - bx.half_extents.y;
        let [front, rear] = faces(bx);
        for f in [front, rear] {
            // Clearance stripes along the lower edge.
            self.glyph(
                Surface::Sign,
                Glyph::Hazard,
                0.62,
                f.at(0.0, bottom + 0.17, 0.012),
                Vec3::new(f.half_len, 0.15, 0.012),
                f.turn(),
            );
            if f.half_len < 2.5 {
                continue;
            }
            let g = if self.b.chance(0.5) {
                Glyph::Shelter
            } else {
                Glyph::Danger
            };
            self.sign(&f, -1.15, f.top + 0.50, 0.40, g, 0.42, 0.42, 0.62);
            self.sign(
                &f,
                1.15,
                f.top + 0.50,
                0.40,
                Glyph::Number,
                0.42,
                0.42,
                0.62,
            );
            // Way ahead for whoever walks towards the exit.
            let goal = self.spec.extraction_gate.as_ref().map(|g| g.position);
            if goal.is_some_and(|g| (g - f.base).dot(f.out) < 0.0) {
                self.sign(&f, 0.0, f.top + 0.50, 0.40, Glyph::Ahead, 0.42, 0.42, 0.62);
            }
            self.b.tall = true;
            for s in [-f.half_len + 0.5, f.half_len - 0.5] {
                self.floodlight(&f, s, f.top + 0.35, 0.45);
            }
            self.b.tall = false;
        }
        // Rolled-up gate under the beam.
        self.b.cube(
            Surface::Shutter,
            0.26,
            front.at(0.0, bottom - 0.10, -front.thick * 0.5),
            front.half(front.half_len * 0.86, 0.11, 0.20),
        );
        self.b.tall = true;
        let f = front;
        let mid = -f.thick * 0.5;
        self.b.cube(
            Surface::Metal,
            0.2,
            f.at(0.0, f.top + 0.06, mid),
            f.half(f.half_len + 0.1, 0.05, f.thick * 0.5 + 0.35),
        );
        for d in [0.30, -f.thick - 0.30] {
            let c = f.at(0.0, f.top + 0.62, d);
            self.b.put(
                Shape::Cube,
                Surface::Mesh,
                0.18,
                c,
                Vec3::new(f.half_len + 0.1, 0.5, 0.006),
                f.turn(),
            );
            self.b.pieces.last_mut().expect("railing").seed = 0.8;
        }
        self.b.bar(
            Surface::Metal,
            0.17,
            f.at(0.0, f.top, mid),
            f.at(0.0, f.top + 1.7, mid),
            0.04,
        );
        self.beacon(f.at(0.0, f.top + 1.7, mid), 0.17);
        // Haunches where a pier really carries the beam.
        self.b.tall = false;
        for side in [-1.0, 1.0] {
            let half = self
                .spec
                .connectors
                .iter()
                .map(|k| k.width * 0.5)
                .filter(|w| *w < f.half_len)
                .fold(0.0f32, f32::max);
            let behind = f.at(side * (half + 0.15), bottom - 0.4, mid);
            let held = half > 0.0
                && self.spec.static_boxes.iter().any(|p| {
                    let d = (behind - p.center).abs();
                    d.x <= p.half_extents.x && d.y <= p.half_extents.y && d.z <= p.half_extents.z
                });
            if held {
                let a = f.at(side * (half + 0.02), bottom - 0.75, mid);
                let c = f.at(side * (half - 0.75), bottom - 0.02, mid);
                self.b.bar(Surface::Metal, color * 0.6, a, c, 0.07);
            }
        }
    }

    fn floodlight(&mut self, f: &Face, s: f32, y: f32, size: f32) {
        self.b.bar(
            Surface::Metal,
            0.15,
            f.at(s, y - 0.4 * size, 0.1),
            f.at(s, y, 0.25),
            0.04 * size,
        );
        let rot = f.turn() * Quat::from_rotation_x(0.55);
        let c = f.at(s, y + 0.1 * size, 0.3);
        self.b.put(
            Shape::Cube,
            Surface::Metal,
            0.18,
            c,
            Vec3::new(0.34, 0.24, 0.10) * size,
            rot,
        );
        self.b.put(
            Shape::Cube,
            Surface::Lamp,
            0.42,
            c + rot * Vec3::Z * (0.105 * size),
            Vec3::new(0.29, 0.19, 0.01) * size,
            rot,
        );
    }

    // ---- level wide ----

    /// Roof of the hospital tent in the hand-made level, with strip lights along the ribs.
    fn tent(&mut self) {
        tent_roof(self.b, self.spec);
        for rib in self
            .spec
            .static_boxes
            .iter()
            .filter(|x| x.name.contains("tent_rib"))
        {
            let y = rib.center.y - rib.half_extents.y - 0.10;
            for side in [-1.0, 1.0] {
                let c = Vec3::new(rib.center.x + side * 2.1, y, rib.center.z);
                self.b.cube(
                    Surface::Metal,
                    0.30,
                    c + Vec3::Y * 0.05,
                    Vec3::new(1.05, 0.03, 0.10),
                );
                self.b
                    .cube(Surface::Lamp, 0.34, c, Vec3::new(0.98, 0.022, 0.035));
            }
        }
        for w in self.spec.static_boxes.iter().filter(|x| {
            x.material_id == 21 && x.collidable && Part::of(&x.name) == Some(Part::Tent)
        }) {
            for f in faces(w) {
                if !self.open(&f, 0.0) {
                    continue;
                }
                let n = (f.half_len * 2.0 / 2.7).floor().max(1.0) as i32;
                for i in 0..n {
                    let s = -f.half_len + (i as f32 + 0.5) * f.half_len * 2.0 / n as f32;
                    // Clear plastic windows, dark at night.
                    self.b.cube(
                        Surface::Pane,
                        0.8,
                        f.at(s, 2.55, 0.006),
                        f.half(0.62, 0.34, 0.010),
                    );
                    self.b.cube(
                        Surface::Cloth,
                        0.62,
                        f.at(s, 2.95, 0.03),
                        f.half(0.68, 0.06, 0.05),
                    );
                }
                if n % 2 == 0 {
                    self.sign(&f, 0.0, 2.5, 0.02, Glyph::Cross, 0.34, 0.34, 0.75);
                }
            }
        }
    }

    /// A hanging factory lamp wherever the level has a light with nothing that glows.
    fn pendants(&mut self) {
        for light in &self.spec.lights {
            let p = light.position;
            // Tin shades over the tables stand for these.
            if light.name.contains("cafe") || self.room_at(p).is_some() {
                continue;
            }
            let source = self.spec.static_boxes.iter().any(|x| {
                (x.ember_intensity > 0.3 || x.material_id == 6)
                    && (x.center - p).length() < 1.2 + x.half_extents.y
            });
            let rift = self
                .spec
                .rift_portals
                .iter()
                .any(|r| (r.position - p).length() < 4.0);
            if source || rift || light.name.contains("rift") || light.name.contains("fire") {
                continue;
            }
            let ceiling = self
                .spec
                .static_boxes
                .iter()
                .filter(|x| {
                    let d = (x.center - p).abs();
                    x.collidable && d.x < x.half_extents.x && d.z < x.half_extents.z
                })
                .map(|x| x.center.y - x.half_extents.y)
                .find(|y| *y > p.y && *y < p.y + 3.0);
            if let Some(y) = ceiling {
                for side in [-1.0, 1.0] {
                    let (c, rot) = (Vec3::new(p.x, y, p.z + side * 0.5), Quat::IDENTITY);
                    let body = Vec3::new(1.1, 0.04, 0.10);
                    self.b.put(
                        Shape::Cube,
                        Surface::Metal,
                        0.30,
                        c - Vec3::Y * 0.04,
                        body,
                        rot,
                    );
                    let tube = Vec3::new(1.02, 0.022, 0.035);
                    self.b.put(
                        Shape::Cube,
                        Surface::Lamp,
                        0.62,
                        c - Vec3::Y * 0.10,
                        tube,
                        rot,
                    );
                }
                continue;
            }
            if span_x(self.spec, p.x, p.z).is_none_or(|(a, b)| b - a > 30.0) {
                self.lamp_post(p);
                continue;
            }
            let c = p + Vec3::Y * 0.16;
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                0.22,
                c + Vec3::Y * 0.06,
                Vec3::new(0.24, 0.05, 0.24),
                Quat::IDENTITY,
            );
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                0.20,
                c + Vec3::Y * 0.17,
                Vec3::new(0.10, 0.09, 0.10),
                Quat::IDENTITY,
            );
            self.b.put(
                Shape::Cylinder,
                Surface::Lamp,
                0.62,
                c - Vec3::Y * 0.01,
                Vec3::new(0.19, 0.03, 0.19),
                Quat::IDENTITY,
            );
            let hook = (p.y + 1.6).max(5.0);
            let up = Vec3::new(p.x, hook, p.z);
            self.b
                .bar(Surface::Metal, 0.11, c + Vec3::Y * 0.2, up, 0.010);
            if let Some((x0, x1)) = span_x(self.spec, p.x, p.z) {
                for x in [x0, x1] {
                    self.b.bar(
                        Surface::Metal,
                        0.11,
                        up,
                        Vec3::new(x, hook + 0.1, p.z),
                        0.012,
                    );
                }
            }
        }
    }

    /// Free-standing street lamp whose head hangs exactly where the light is.
    fn lamp_post(&mut self, p: Vec3) {
        // In a lane the lamp hangs from the nearest wall, nothing stands in the way.
        let wall = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
            .into_iter()
            .filter_map(|d| {
                self.spec
                    .static_boxes
                    .iter()
                    .filter(|x| x.collidable && x.center.y + x.half_extents.y > p.y + 0.6)
                    .filter_map(|x| {
                        let to = x.center - p;
                        let gap = to.dot(d) - (x.half_extents * d).abs().element_sum();
                        let aside = d.cross(Vec3::Y).abs();
                        let near = to.dot(aside).abs() < (x.half_extents * aside).element_sum();
                        (near && gap > 0.2 && gap < 6.0).then_some(gap)
                    })
                    .min_by(f32::total_cmp)
                    .map(|gap| (gap, d))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let head = p + Vec3::Y * 0.32;
        if let Some((gap, d)) = wall {
            let root = p + d * gap;
            self.b
                .bar(Surface::Metal, 0.22, root + Vec3::Y * 0.32, head, 0.035);
            self.b.bar(
                Surface::Metal,
                0.22,
                root - Vec3::Y * 0.4,
                head - d * (gap * -0.4),
                0.025,
            );
            self.hung_lamp(p, Vec3::ZERO);
            return;
        }
        let side = [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
            .into_iter()
            .map(|d| p + d * 1.5)
            .find(|q| self.reach.at(q.x, q.z) && self.free(Vec3::new(q.x, 0.0, q.z), 0.3))
            .unwrap_or(p + Vec3::X * 1.5);
        let foot = Vec3::new(side.x, 0.0, side.z);
        let neck = foot + Vec3::Y * (p.y + 0.15);
        self.b
            .bar(Surface::Metal, 0.24, foot, foot + Vec3::Y * 1.1, 0.085);
        self.b.bar(Surface::Metal, 0.22, foot, neck, 0.05);
        self.b.bar(Surface::Metal, 0.22, neck, head, 0.035);
        self.hung_lamp(p, (p - side).abs() * 0.1);
    }

    fn hung_lamp(&mut self, p: Vec3, less: Vec3) {
        let c = Vec3::new(p.x, p.y + 0.24, p.z);
        self.b
            .cube(Surface::Metal, 0.20, c, Vec3::new(0.30, 0.06, 0.30) - less);
        self.b.cube(
            Surface::Lamp,
            0.62,
            c - Vec3::Y * 0.07,
            Vec3::new(0.16, 0.02, 0.16),
        );
    }

    /// Cables from pole to pole and bundles across the street.
    fn cables(&mut self) {
        self.b.tall = true;
        let poles = std::mem::take(&mut self.poles);
        for (i, a) in poles.iter().enumerate() {
            let mut near: Vec<(f32, Vec3)> = poles[i + 1..]
                .iter()
                .map(|p| ((*p - *a).length(), *p))
                .filter(|(d, _)| *d < 17.0)
                .collect();
            near.sort_by(|p, q| p.0.total_cmp(&q.0));
            for (d, p) in near.into_iter().take(2) {
                let n = 2 + (self.b.f() * 2.0) as i32;
                let side = (p - *a).cross(Vec3::Y).normalize_or_zero();
                for k in 0..n {
                    let o = side * ((k as f32 - 0.5) * 0.42) + Vec3::Y * (-(k % 2) as f32 * 0.55);
                    let sag = d * self.b.range(0.03, 0.065);
                    self.b.wire(*a + o, p + o, sag, 0.013);
                }
            }
        }
        self.poles = poles;
        self.b.tall = false;
    }

    /// Worn paint on the road: lane dashes, crossings, arrows, manholes.
    fn ground_marks(&mut self) {
        let floor = |c: &mut Self, g: Glyph, p: Vec3, hx: f32, hz: f32, yaw: f32| {
            if c.reach.at(p.x, p.z) && c.free(p, hx.max(hz) * 0.7) {
                let at = Vec3::new(p.x, 0.006, p.z);
                let rot = Quat::from_rotation_y(yaw);
                c.glyph(Surface::Mark, g, 0.62, at, Vec3::new(hx, 0.004, hz), rot);
            }
        };
        let gates: Vec<Vec3> = self
            .spec
            .static_boxes
            .iter()
            .filter(|x| {
                x.collidable
                    && x.center.y - x.half_extents.y > 3.0
                    && x.half_extents.x > 2.5
                    && x.half_extents.z < 1.0
            })
            .map(|x| x.center)
            .collect();
        for g in &gates {
            for i in 0..6 {
                let x = g.x - 2.0 + i as f32 * 0.8;
                floor(
                    self,
                    Glyph::Paint,
                    Vec3::new(x, 0.0, g.z + 1.9),
                    0.22,
                    1.0,
                    0.0,
                );
            }
        }
        let zones: Vec<(Vec3, Vec3)> = self
            .spec
            .zones
            .iter()
            .map(|z| (z.bounds_min, z.bounds_max))
            .collect();
        for (lo, hi) in zones {
            // Only streets; a zone of a big city gets its lanes from its road boxes.
            if hi.x - lo.x > 40.0 {
                continue;
            }
            let x = (lo.x + hi.x) * 0.5;
            let mut z = lo.z + 1.5;
            let mut i = 0;
            while z < hi.z - 1.0 {
                if gates.iter().all(|g| (g.z + 1.9 - z).abs() > 2.0) {
                    if i % 4 == 2 {
                        floor(
                            self,
                            Glyph::Ahead,
                            Vec3::new(x + 1.5, 0.0, z),
                            0.55,
                            0.85,
                            0.0,
                        );
                    }
                    floor(self, Glyph::Paint, Vec3::new(x, 0.0, z), 0.06, 0.75, 0.0);
                }
                z += 3.1;
                i += 1;
            }
            let m = Vec3::new(x - 1.7, 0.0, (lo.z + hi.z) * 0.5 + 1.0);
            floor(self, Glyph::Manhole, m, 0.38, 0.38, 0.3);
        }
        let roads: Vec<&StaticBoxSpec> = self
            .spec
            .static_boxes
            .iter()
            .filter(|x| Part::of(&x.name) == Some(Part::Road) && !x.name.contains("bridge"))
            .collect();
        // True inside any other road, `extra` metres beyond its edge included.
        let inside = |p: Vec3, own: &StaticBoxSpec, extra: f32| {
            roads.iter().any(|x| {
                let d = Quat::from_rotation_y(-x.yaw) * (p - x.center);
                x.name != own.name
                    && d.x.abs() < x.half_extents.x + extra
                    && d.z.abs() < x.half_extents.z + extra
            })
        };
        for road in &roads {
            let h = road.half_extents;
            // A round square made of turned pieces has no lanes.
            if road.name.contains("square") || h.x.min(h.z) < 2.0 {
                continue;
            }
            let along_z = h.z >= h.x;
            let (len, wide) = if along_z { (h.z, h.x) } else { (h.x, h.z) };
            let quarter = if along_z {
                0.0
            } else {
                std::f32::consts::FRAC_PI_2
            };
            let turn = Quat::from_rotation_y(road.yaw + quarter);
            let foot = road.center + Vec3::Y * (h.y + 0.004);
            let at = |s: f32, d: f32| foot + turn * Vec3::new(d, 0.0, s);
            let lane = !road.name.contains("hush") && !road.name.contains("embankment");
            let mut s = -len + 1.5;
            let mut before = inside(at(s, 0.0), road, 0.3);
            while s < len - 1.5 {
                let next = s + 4.2;
                let now = inside(at(next.min(len), 0.0), road, 0.3);
                let clear = |c: &Self| {
                    let p = at(s, 0.0);
                    !before && c.reach.at(p.x, p.z) && c.free(p, 0.6)
                };
                if clear(self) && lane {
                    if before != now && wide > 3.9 {
                        // Crossing right before the junction.
                        let n = (wide * 2.0 / 0.95) as i32;
                        for i in 0..n {
                            let d = -wide + (i as f32 + 0.5) * 2.0 * wide / n as f32;
                            let half = Vec3::new(0.24, 0.005, 1.3);
                            self.glyph(Surface::Mark, Glyph::Paint, 0.62, at(s, d), half, turn);
                        }
                    } else {
                        let half = Vec3::new(0.06, 0.005, 0.9);
                        self.glyph(Surface::Mark, Glyph::Paint, 0.62, at(s, 0.0), half, turn);
                    }
                    if self.b.chance(0.07) {
                        let half = Vec3::new(0.38, 0.005, 0.38);
                        let p = at(s + 1.6, wide * 0.45);
                        self.glyph(Surface::Mark, Glyph::Manhole, 0.5, p, half, turn);
                    }
                }
                before = now;
                s = next;
            }
        }
        // Kerb stones around every block, wherever no road runs over its edge.
        for block in &self.spec.static_boxes {
            if Part::of(&block.name) != Some(Part::Pavement) || !block.name.ends_with("_kerb") {
                continue;
            }
            for f in sides(block) {
                let n = (f.half_len * 2.0 / 4.0).round().max(1.0) as i32;
                let w = f.half_len / n as f32;
                for i in 0..n {
                    let s = -f.half_len + (2 * i + 1) as f32 * w;
                    let p = f.at(s, 0.0, -0.08);
                    if inside(p, block, w) || !self.reach.at(p.x, p.z) {
                        continue;
                    }
                    self.b.cube(
                        Surface::Concrete,
                        0.44,
                        p + Vec3::Y * 0.02,
                        f.half(w * 0.985, 0.03, 0.08),
                    );
                }
            }
        }
    }

    /// Tower blocks, cranes and the Wall beyond the level, and dark ground under them.
    fn horizon(&mut self) {
        let Some(slab) = self
            .spec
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
        let (mut c, mut h) = (slab.center, slab.half_extents);
        let city = is_whole_city(self.spec);
        if city {
            // The ground may come in several slabs with a river between them.
            let (mut lo, mut hi) = (c - h, c + h);
            for x in self.spec.static_boxes.iter().filter(|x| x.collidable) {
                lo = lo.min(x.center - x.half_extents);
                hi = hi.max(x.center + x.half_extents);
            }
            (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        }
        // Leave a hole-free floor a little lower, so it never flickers against the level.
        self.b.cube(
            Surface::Skyline,
            0.16,
            Vec3::new(c.x, if city { -2.4 } else { -0.62 }, c.z),
            Vec3::new(h.x + 700.0, 0.1, h.z + 700.0),
        );
        self.b.tall = true;
        if city {
            // The map holds its own city: outside there is only empty land.
            for i in 0..46 {
                let a = i as f32 / 46.0 * std::f32::consts::TAU;
                let far = self.b.range(40.0, 120.0);
                // Around the edge of the map, not in a circle, or the corners would be buried.
                let (x, z) = (a.cos(), a.sin());
                let out = 1.0 / x.abs().max(z.abs());
                let p = Vec3::new(
                    c.x + x * out * (h.x + 40.0 + far),
                    -0.6,
                    c.z + z * out * (h.z + 40.0 + far),
                );
                let (up, len) = (self.b.range(3.0, 11.0), self.b.range(35.0, 70.0));
                let turn = Quat::from_rotation_y(-a + self.b.range(-0.4, 0.4));
                self.b.put(
                    Shape::Gable,
                    Surface::Skyline,
                    0.30,
                    p,
                    Vec3::new(38.0, up, len),
                    turn,
                );
            }
            self.b.tall = false;
            return;
        }
        self.far_wall(c, h);
        for ring in 0..2 {
            let gap = if ring == 0 { 13.0 } else { 34.0 };
            let (rx, rz) = (h.x + gap, h.z + gap);
            let around = 4.0 * (rx + rz);
            let count = (around / if ring == 0 { 12.0 } else { 17.0 }) as i32;
            for i in 0..count {
                let t = (i as f32 + self.b.range(0.15, 0.85)) / count as f32 * around;
                let (x, z) = if t < 2.0 * rx {
                    (t - rx, -rz)
                } else if t < 2.0 * rx + 2.0 * rz {
                    (rx, t - 2.0 * rx - rz)
                } else if t < 4.0 * rx + 2.0 * rz {
                    (t - 3.0 * rx - 2.0 * rz, rz)
                } else {
                    (-rx, t - 4.0 * rx - 3.0 * rz)
                };
                // The Wall itself stands to the north.
                if z < -rz + 1.0 {
                    continue;
                }
                let floors = 4.0 + (self.b.f() * 6.0).floor() + ring as f32 * 3.0;
                let hh = floors * STOREY * 0.5;
                let half = Vec3::new(self.b.range(3.5, 7.5), hh, self.b.range(3.2, 5.0));
                let p = Vec3::new(c.x + x, 0.0, c.z + z);
                let turn = Quat::from_rotation_y(if self.b.chance(0.5) {
                    0.0
                } else {
                    std::f32::consts::FRAC_PI_2
                });
                let tone = self.b.range(0.24, 0.42);
                self.b.put(
                    Shape::Cube,
                    Surface::Tower,
                    tone,
                    p + Vec3::Y * hh,
                    half,
                    turn,
                );
                if self.b.chance(0.28) {
                    // Broken crown.
                    for k in 0..3 {
                        let o = turn * Vec3::new((k as f32 - 1.0) * half.x * 0.66, 0.0, 0.0);
                        let r = self.b.range(0.6, 3.4);
                        let part = Vec3::new(half.x * 0.32, r, half.z * 0.9);
                        self.b.put(
                            Shape::Cube,
                            Surface::Tower,
                            tone,
                            p + o + Vec3::Y * (hh * 2.0 + r * 0.6),
                            part,
                            turn,
                        );
                    }
                } else {
                    let a = p + Vec3::Y * (hh * 2.0);
                    let up = self.b.range(2.0, 5.0);
                    self.b.bar(Surface::Skyline, 0.3, a, a + Vec3::Y * up, 0.07);
                    self.b.put(
                        Shape::Cube,
                        Surface::Skyline,
                        tone,
                        a + turn * Vec3::new(half.x * 0.4, 0.9, 0.0),
                        Vec3::new(1.4, 0.9, 1.4),
                        turn,
                    );
                }
            }
        }
        for (x, z, yaw) in [(1.0f32, -0.45, 0.7f32), (-1.0, 0.2, 2.4)] {
            self.crane(Vec3::new(c.x + x * (h.x + 24.0), 0.0, c.z + z * h.z), yaw);
        }
        self.b.tall = false;
    }

    fn far_wall(&mut self, c: Vec3, h: Vec3) {
        let (top, z, tone) = (38.0, c.z - h.z - 21.0, 0.30);
        let half = h.x + 70.0;
        self.b.cube(
            Surface::Bulwark,
            tone,
            Vec3::new(c.x, top * 0.5, z - 3.0),
            Vec3::new(half, top * 0.5, 3.0),
        );
        let n = (half * 2.0 / 13.0) as i32;
        for i in 0..=n {
            let x = c.x - half + i as f32 * half * 2.0 / n as f32;
            let up = self.b.range(-2.5, 1.5);
            let merlon = 1.1 + self.b.f() * 1.2;
            self.b.cube(
                Surface::Bulwark,
                tone * 1.12,
                Vec3::new(x, (top + up) * 0.5, z + 0.9),
                Vec3::new(1.7, (top + up) * 0.5, 1.2),
            );
            self.b.cube(
                Surface::Bulwark,
                tone,
                Vec3::new(x + 6.0, top + 0.6, z - 1.5),
                Vec3::new(2.4, merlon, 1.5),
            );
            if i % 2 == 0 {
                self.beacon(Vec3::new(x, top + up, z + 1.2), 0.42);
            }
        }
        // The great gate and its lintel.
        self.b.cube(
            Surface::Skyline,
            0.12,
            Vec3::new(c.x, 7.0, z + 0.2),
            Vec3::new(4.6, 7.0, 0.3),
        );
        self.b.cube(
            Surface::Bulwark,
            tone * 1.2,
            Vec3::new(c.x, 14.8, z + 1.0),
            Vec3::new(6.4, 0.9, 1.4),
        );
    }

    fn crane(&mut self, foot: Vec3, yaw: f32) {
        let h = 34.0;
        let tone = 0.34;
        let turn = Quat::from_rotation_y(yaw);
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let o = turn * Vec3::new(x * 0.7, 0.0, z * 0.7);
            self.b.bar(
                Surface::Skyline,
                tone,
                foot + o,
                foot + o + Vec3::Y * h,
                0.10,
            );
        }
        for i in 0..14 {
            let y = Vec3::Y * (i as f32 * h / 14.0);
            let s = if i % 2 == 0 { 0.7 } else { -0.7 };
            let a = foot + turn * Vec3::new(-s, 0.0, 0.7) + y;
            let b = foot + turn * Vec3::new(s, 0.0, 0.7) + y + Vec3::Y * (h / 14.0);
            self.b.bar(Surface::Skyline, tone, a, b, 0.06);
        }
        let head = foot + Vec3::Y * h;
        let out = turn * Vec3::X;
        self.b.bar(
            Surface::Skyline,
            tone,
            head - out * 8.0,
            head + out * 26.0,
            0.28,
        );
        self.b
            .bar(Surface::Skyline, tone, head, head + Vec3::Y * 5.0, 0.18);
        for far in [head - out * 7.5, head + out * 22.0] {
            self.b
                .bar(Surface::Skyline, tone, head + Vec3::Y * 5.0, far, 0.06);
        }
        self.b.put(
            Shape::Cube,
            Surface::Skyline,
            tone,
            head - out * 7.2 - Vec3::Y * 1.2,
            Vec3::new(1.4, 1.2, 0.9),
            turn,
        );
        self.beacon(head + Vec3::Y * 5.0, 0.35);
    }
}
