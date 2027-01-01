//! The cafe "Last Shift": the warm room the hero has to miss later. Boxes named `cafe_*` give
//! the walls, the furniture and where the glass is; everything on and above them is drawn here.

use super::*;

impl City<'_> {
    pub(super) fn cafe(&mut self) {
        let Some(at) = self.rooms.iter().position(|r| r.look == Look::Cafe) else {
            return;
        };
        let (lo, hi) = (self.rooms[at].lo, self.rooms[at].hi);
        let panes = self.rooms[at].windows.unwrap_or((lo + hi) * 0.5);
        self.b.zone = at as u8 + 1;
        let spec = self.spec;
        let self_rooms = &self.rooms.clone();
        let within = |p: Vec3| p.x > lo.x && p.x < hi.x && p.z > lo.z && p.z < hi.z;
        let named = |part: Part| {
            spec.static_boxes.iter().filter(move |x| {
                Part::of(&x.name) == Some(part)
                    && x.name.starts_with("cafe")
                    && self_rooms
                        .iter()
                        .position(|r| r.holds(x.center))
                        .is_none_or(|i| i == at)
            })
        };
        // Small boxes on the tables are dishes: `table` brings its own.
        let tables: Vec<&StaticBoxSpec> = named(Part::CafeTable)
            .filter(|x| x.half_extents.y > 0.2)
            .collect();

        // Inner wall faces, told by the room lying in front of them.
        let mut inner: Vec<Face> = Vec::new();
        for bx in named(Part::CafeWall) {
            for f in sides(bx) {
                if f.half_len < 0.12 || (f.thick > 1.0 && f.half_len < 0.5) {
                    continue;
                }
                let foot = bx.center.y - bx.half_extents.y;
                if within(f.at(0.0, 0.0, 0.3)) {
                    self.wainscot(&f, foot);
                    if foot < 0.3 && f.top > 2.2 {
                        inner.push(f);
                    }
                } else if foot < 0.3 {
                    self.cafe_front(&f, foot);
                }
            }
        }
        for bx in named(Part::CafeWindow) {
            self.window_frame(bx);
        }
        let what = |x: &StaticBoxSpec, tail: &str| x.name.ends_with(tail);
        let counter = named(Part::CafeCounter).find(|x| what(x, "_main"));
        let machine = named(Part::CafeCounter).find(|x| what(x, "_machine"));
        let shelf = named(Part::CafeCounter).find(|x| what(x, "_shelf"));
        for bx in named(Part::CafeCounter) {
            let dish = bx.half_extents.y < 0.2 || bx.name.contains("_cup");
            if !(dish || what(bx, "_machine") || what(bx, "_shelf") || what(bx, "_top")) {
                let main = counter.is_some_and(|c| c.name == bx.name);
                self.counter(bx, &inner, main, machine, shelf);
            }
        }
        for bx in named(Part::CafeCounter).filter(|x| x.name.contains("_cup")) {
            self.cup(bx.center - Vec3::Y * bx.half_extents.y, false);
        }
        for bx in named(Part::CafeCounter).filter(|x| what(x, "_dough")) {
            let h = bx.half_extents;
            let c = bx.center - Vec3::Y * h.y * 0.3;
            self.b.cube(
                Surface::Timber,
                0.50,
                bx.center - Vec3::Y * (h.y - 0.01),
                h * Vec3::new(1.3, 0.1, 1.2),
            );
            for (at, k) in [
                (Vec3::ZERO, 1.0),
                (Vec3::new(h.x * 0.95, -0.01, h.z * 0.5), 0.45),
            ] {
                let half = Vec3::new(h.x.min(h.z) * k, h.y * (0.5 + k * 0.4), h.x.min(h.z) * k);
                self.b.put(
                    Shape::Cylinder,
                    Surface::Cloth,
                    0.80,
                    c + at,
                    half,
                    Quat::IDENTITY,
                );
            }
        }
        for bx in &tables {
            self.table(bx, within(bx.center));
        }
        for bx in named(Part::CafeChair) {
            let nearest = tables
                .iter()
                .map(|t| t.center - bx.center)
                .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
                .unwrap_or(Vec3::Z);
            // Half of them go over when everybody runs.
            let falls = self.b.chance(0.5);
            self.chair(bx, nearest, falls);
        }
        for bx in named(Part::CafeAwning) {
            self.striped_awning(bx, (lo + hi) * 0.5);
        }
        for bx in named(Part::CafeSign) {
            self.hanging_sign(bx);
        }
        for bx in named(Part::CafeTerrace) {
            self.string_lights(bx, panes);
        }
        self.ceiling(lo, hi, &tables, counter);
    }

    /// Dark boards up to the hip with a rail, as in every place that has been wiped for decades.
    fn wainscot(&mut self, f: &Face, foot: f32) {
        if foot > 0.4 {
            return;
        }
        let h = 1.02f32.min(f.top - 0.02);
        let n = (f.half_len * 2.0 / 0.62).round().max(1.0) as i32;
        let w = f.half_len / n as f32;
        for i in 0..n {
            let s = -f.half_len + (2 * i + 1) as f32 * w;
            self.b.cube(
                Surface::Timber,
                0.30,
                f.at(s, foot + (h - foot) * 0.5, 0.012),
                f.half(w * 0.985, (h - foot) * 0.5, 0.012),
            );
        }
        for (y, t) in [(h, 0.030), (foot + 0.06, 0.05)] {
            self.b.cube(
                Surface::Timber,
                0.22,
                f.at(0.0, y, 0.02),
                f.half(f.half_len, t, 0.026),
            );
        }
    }

    /// Street side: tiled foot, pale bands, flower boxes under the glass.
    fn cafe_front(&mut self, f: &Face, foot: f32) {
        self.b.cube(
            Surface::Checker,
            0.34,
            f.at(0.0, foot + 0.24, 0.014),
            f.half(f.half_len, 0.24, 0.014),
        );
        let y = f.top - 0.05;
        self.b.cube(
            Surface::Concrete,
            0.62,
            f.at(0.0, y, 0.04),
            f.half(f.half_len + 0.03, 0.05, 0.05),
        );
        if f.top < 1.4 && f.half_len > 0.6 {
            let n = (f.half_len / 0.65).floor().max(1.0) as i32;
            for i in 0..n {
                let s = -f.half_len + (2 * i + 1) as f32 * f.half_len / n as f32;
                let at = f.at(s, f.top - 0.06, 0.13);
                self.b
                    .cube(Surface::Timber, 0.30, at, f.half(0.52, 0.09, 0.11));
                for k in 0..4 {
                    let p = f.at(s - 0.38 + k as f32 * 0.25, f.top - 0.10, 0.13);
                    self.plant(p, 0.62);
                }
            }
        } else if f.half_len > 0.7 && f.top > 2.4 {
            // Two repaired claw marks among the ordinary things of a wall.
            let s = self.b.range(-0.3, 0.3) * f.half_len;
            self.mark(f, s, 1.5, Glyph::Claws, 0.4, 0.5, 0.2);
            self.b.cube(
                Surface::Metal,
                0.34,
                f.at(s + 0.12, 1.42, 0.018),
                f.half(0.30, 0.22, 0.012),
            );
            self.bolts(f, s + 0.12, 1.42, 0.30, 0.22);
        }
    }

    /// Wooden frame around a pane. The glass itself is drawn as an effect, so it is clear.
    pub(super) fn window_frame(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let along = if h.x >= h.z { Vec3::X } else { Vec3::Z };
        let across = Vec3::new(along.z, 0.0, along.x);
        let (wide, deep) = (h.x.max(h.z), h.x.min(h.z).clamp(0.05, 0.12));
        let half = |s: f32, y: f32, d: f32| along * s + across * d + Vec3::Y * y;
        for side in [-1.0, 1.0] {
            self.b.cube(
                Surface::Timber,
                0.24,
                c + along * (side * (wide - 0.04)),
                half(0.04, h.y, deep),
            );
            self.b.cube(
                Surface::Timber,
                0.24,
                c + Vec3::Y * (side * (h.y - 0.04)),
                half(wide, 0.04, deep),
            );
        }
        // One transom high up and thin posts: the view of the square stays open.
        let y = h.y * 0.52;
        self.b.cube(
            Surface::Timber,
            0.24,
            c + Vec3::Y * y,
            half(wide, 0.022, deep * 0.7),
        );
        let n = (wide / 0.95).round().max(1.0) as i32;
        for i in 1..n {
            let s = -wide + 2.0 * wide * i as f32 / n as f32;
            self.b.cube(
                Surface::Timber,
                0.24,
                c + along * s,
                half(0.022, h.y, deep * 0.7),
            );
        }
        self.b.cube(
            Surface::Timber,
            0.34,
            c - Vec3::Y * (h.y - 0.01),
            half(wide + 0.05, 0.025, deep + 0.10),
        );
    }

    pub(super) fn cup(&mut self, at: Vec3, plate: bool) {
        if plate {
            let dish = Vec3::new(0.075, 0.006, 0.075);
            self.b.put(
                Shape::Cylinder,
                Surface::China,
                0.80,
                at + Vec3::Y * 0.006,
                dish,
                Quat::IDENTITY,
            );
        }
        let y = if plate { 0.055 } else { 0.045 };
        let mug = Vec3::new(0.040, 0.043, 0.040);
        self.b.put(
            Shape::Cylinder,
            Surface::China,
            0.86,
            at + Vec3::Y * y,
            mug,
            Quat::IDENTITY,
        );
        let coffee = Vec3::new(0.034, 0.002, 0.034);
        self.b.put(
            Shape::Cylinder,
            Surface::China,
            0.05,
            at + Vec3::Y * (y + 0.043),
            coffee,
            Quat::IDENTITY,
        );
        let ear = Quat::from_rotation_y(self.b.f() * 6.3);
        self.b.put(
            Shape::Cube,
            Surface::China,
            0.80,
            at + Vec3::Y * y + ear * Vec3::X * 0.052,
            Vec3::new(0.014, 0.020, 0.006),
            ear,
        );
    }

    pub(super) fn table(&mut self, bx: &StaticBoxSpec, indoors: bool) {
        let (c, h) = (bx.center, bx.half_extents);
        let foot = c - Vec3::Y * h.y;
        let top = c.y + h.y;
        let round = (h.x - h.z).abs() < 0.05;
        let r = h.x.min(h.z);
        let (shape, plate) = if round {
            (Shape::Cylinder, Vec3::new(r, 0.022, r))
        } else {
            (Shape::Cube, Vec3::new(h.x, 0.022, h.z))
        };
        let at = Vec3::new(c.x, top - 0.022, c.z);
        self.b
            .put(shape, Surface::Timber, 0.44, at, plate, Quat::IDENTITY);
        self.b.put(
            shape,
            Surface::Metal,
            0.20,
            at - Vec3::Y * 0.03,
            plate * Vec3::new(0.96, 0.5, 0.96),
            Quat::IDENTITY,
        );
        self.b
            .bar(Surface::Metal, 0.16, foot, at - Vec3::Y * 0.02, 0.035);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.16,
            foot + Vec3::Y * 0.015,
            Vec3::new(r * 0.55, 0.015, r * 0.55),
            Quat::IDENTITY,
        );
        let set = Vec3::new(c.x, top, c.z);
        let reach = Vec3::new(h.x - 0.13, 0.0, h.z - 0.13).max(Vec3::splat(0.05));
        for i in 0..2 + i32::from(self.b.chance(0.4)) {
            let a = i as f32 * 2.4 + self.b.range(0.0, 0.8);
            let p = set + Vec3::new(a.cos() * reach.x, 0.0, a.sin() * reach.z) * 0.85;
            self.cup(p, true);
        }
        // Sugar, a napkin holder, one flower in a shell case.
        let p = set + Vec3::new(0.05, 0.0, -0.03);
        self.b.put(
            Shape::Cylinder,
            Surface::China,
            0.42,
            p + Vec3::Y * 0.06,
            Vec3::new(0.022, 0.06, 0.022),
            Quat::IDENTITY,
        );
        self.b.bar(
            Surface::Grass,
            0.30,
            p,
            p + Vec3::new(0.02, 0.22, 0.01),
            0.004,
        );
        let tilt = tumble(self.b.f() * 6.0, 0.5, 0.3);
        self.b.put(
            Shape::Cube,
            Surface::China,
            0.85,
            p + Vec3::new(0.02, 0.23, 0.01),
            Vec3::new(0.026, 0.012, 0.026),
            tilt,
        );
        self.b.cube(
            Surface::China,
            0.75,
            set + Vec3::new(-0.09, 0.045, 0.04),
            Vec3::new(0.045, 0.045, 0.015),
        );
        if self.b.chance(0.45) {
            // Today's paper.
            let turn = Quat::from_rotation_y(self.b.f() * 6.3)
                * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
            let p = set + Vec3::new(-reach.x * 0.3, 0.006, -reach.z * 0.5);
            let half = Vec3::new(0.13, 0.17, 0.004);
            self.glyph(Surface::Sign, Glyph::Squiggles, 0.70, p, half, turn);
            self.paper_tone();
        }
        let covered = self.spec.static_boxes.iter().any(|x| {
            let d = (x.center - set).abs() - x.half_extents;
            Part::of(&x.name) == Some(Part::CafeAwning) && d.x < 0.3 && d.z < 0.3
        });
        if !indoors && !covered {
            self.parasol(set);
        }
    }

    /// Squiggles are chalk on black by default. Paper is the other way round.
    pub(super) fn paper_tone(&mut self) {
        let last = self.b.pieces.last_mut().expect("just added");
        last.ember = -1.0;
    }

    /// Striped shade over a terrace table, above everybody's head.
    fn parasol(&mut self, set: Vec3) {
        let top = Vec3::new(set.x, 2.62, set.z);
        self.b
            .bar(Surface::Metal, 0.30, set, top + Vec3::Y * 0.12, 0.022);
        self.b.tall = true;
        for i in 0..8 {
            let a = i as f32 * std::f32::consts::FRAC_PI_4;
            let turn = Quat::from_rotation_y(a);
            let out = turn * Vec3::X;
            let tone = if i % 2 == 0 { 0.70 } else { 0.24 };
            let rot = turn * Quat::from_rotation_z(-0.36);
            let c = top + out * 0.62 - Vec3::Y * 0.13;
            self.b.put(
                Shape::Cube,
                Surface::Cloth,
                tone,
                c,
                Vec3::new(0.66, 0.008, 0.40),
                rot,
            );
            self.b.put(
                Shape::Cube,
                Surface::Cloth,
                tone * 0.85,
                top + out * 1.24 - Vec3::Y * 0.42,
                Vec3::new(0.008, 0.07, 0.48),
                turn,
            );
        }
        self.b.tall = false;
    }

    /// `falls`: lies on its back after the attack.
    pub(super) fn chair(&mut self, bx: &StaticBoxSpec, to_table: Vec3, falls: bool) {
        if !falls {
            self.chair_at(bx, to_table, false);
            return;
        }
        self.b.phase = 1;
        self.chair_at(bx, to_table, false);
        self.b.phase = 2;
        self.chair_at(bx, to_table, true);
        self.b.phase = 0;
    }

    fn chair_at(&mut self, bx: &StaticBoxSpec, to_table: Vec3, lying: bool) {
        let (c, h) = (bx.center, bx.half_extents);
        let foot = c - Vec3::Y * h.y;
        let r = h.x.min(h.z);
        let yaw = to_table.x.atan2(to_table.z);
        let turn = Quat::from_rotation_y(
            (yaw * 2.0 / std::f32::consts::PI).round() * std::f32::consts::FRAC_PI_2
                + self.b.range(-0.12, 0.12),
        );
        let (foot, turn) = if lying {
            let away = turn * Quat::from_rotation_y(self.b.range(-0.8, 0.8));
            let back = away * Vec3::new(0.0, r + 0.02, 0.15);
            (
                foot + back,
                away * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            )
        } else {
            (foot, turn)
        };
        let at = |x: f32, y: f32, z: f32| foot + turn * Vec3::new(x * r, y, z * r);
        let seat = 0.45f32.min(h.y * 2.0);
        self.b.put(
            Shape::Cube,
            Surface::Timber,
            0.40,
            at(0.0, seat - 0.02, 0.0),
            Vec3::new(r * 0.92, 0.02, r * 0.88),
            turn,
        );
        for x in [-0.82, 0.82] {
            self.b.bar(
                Surface::Metal,
                0.17,
                at(x, 0.0, 0.80),
                at(x * 0.9, seat, 0.72),
                0.014,
            );
            let (a, b) = (at(x, 0.0, -0.95), at(x * 0.95, 0.88, -0.98));
            self.b.bar(Surface::Metal, 0.17, a, b, 0.015);
        }
        for y in [0.60, 0.72, 0.84] {
            self.b.put(
                Shape::Cube,
                Surface::Timber,
                0.36,
                at(0.0, y, -0.95),
                Vec3::new(r * 0.86, 0.038, 0.012),
                turn,
            );
        }
        if self.b.chance(0.18) {
            // Somebody's coat over the back.
            self.b.put(
                Shape::Cube,
                Surface::Cloth,
                0.24,
                at(0.0, 0.66, -1.0),
                Vec3::new(r * 0.80, 0.24, 0.05),
                turn,
            );
        }
    }

    fn counter(
        &mut self,
        bx: &StaticBoxSpec,
        walls: &[Face],
        main: bool,
        machine: Option<&StaticBoxSpec>,
        shelf: Option<&StaticBoxSpec>,
    ) {
        let (c, h) = (bx.center, bx.half_extents);
        let along_x = h.x >= h.z;
        // The barista stands on the side of the nearest wall.
        let behind = walls
            .iter()
            .filter(|f| (f.out.x.abs() < 0.5) == along_x)
            .min_by(|a, b| {
                let d = |f: &Face| (c - f.base).dot(f.out).abs();
                d(a).total_cmp(&d(b))
            })
            .copied();
        let out = behind.map_or(if along_x { Vec3::Z } else { Vec3::X }, |f| f.out);
        let along = Vec3::Y.cross(out);
        let (len, deep) = (h.x.max(h.z), h.x.min(h.z));
        let top = c.y + h.y;
        let foot = Vec3::new(c.x, c.y - h.y, c.z);
        let half = |s: f32, y: f32, d: f32| (along * s + out * d).abs() + Vec3::Y * y;
        let at = |s: f32, y: f32, d: f32| foot + along * s + out * d + Vec3::Y * y;
        let tall = h.y * 2.0;
        self.b.cube(
            Surface::Checker,
            0.10,
            at(0.0, 0.05, 0.0),
            half(len + 0.004, 0.05, deep + 0.004),
        );
        let n = (len * 2.0 / 0.75).round().max(1.0) as i32;
        for i in 0..n {
            let w = len / n as f32;
            let s = -len + (2 * i + 1) as f32 * w;
            self.b.cube(
                Surface::Timber,
                0.36,
                at(s, tall * 0.52, deep + 0.012),
                half(w * 0.86, tall * 0.36, 0.014),
            );
        }
        self.b.cube(
            Surface::China,
            0.60,
            at(0.0, tall + 0.018, 0.03),
            half(len + 0.05, 0.022, deep + 0.09),
        );
        let top = top + 0.04;
        if !main {
            self.cup(Vec3::new(c.x, top, c.z), true);
            return;
        }
        let up = |s: f32, y: f32, d: f32| {
            let p = at(s, 0.0, d);
            Vec3::new(p.x, top + y, p.z)
        };
        // The machine: a steel body, a boiler, two handles, cups warming on the lid.
        // Where the level puts it, else on the left.
        let m = machine.map_or(-len * 0.45, |x| (x.center - c).dot(along));
        // The other things keep clear of it.
        let flip = if m > 0.0 { -1.0 } else { 1.0 };
        for (y, hy, d, hd, tone) in [
            (0.05, 0.05, 0.0, 0.24, 0.20),
            (0.30, 0.17, -0.06, 0.17, 0.62),
            (0.44, 0.05, 0.02, 0.25, 0.70),
        ] {
            self.b
                .cube(Surface::Metal, tone, up(m, y, d), half(0.42, hy, hd));
        }
        let lying = Quat::from_rotation_arc(Vec3::Y, along);
        self.b.put(
            Shape::Cylinder,
            Surface::China,
            0.55,
            up(m, 0.62, -0.05),
            Vec3::new(0.13, 0.36, 0.13),
            lying,
        );
        for s in [-0.2, 0.2] {
            self.b.cube(
                Surface::Metal,
                0.14,
                up(m + s, 0.33, 0.15),
                half(0.045, 0.05, 0.05),
            );
            let (a, b) = (up(m + s, 0.30, 0.17), up(m + s + 0.03, 0.27, 0.34));
            self.b.bar(Surface::Timber, 0.12, a, b, 0.016);
            self.cup(up(m + s, 0.10, 0.12), false);
        }
        self.b.bar(
            Surface::Metal,
            0.60,
            up(m + 0.45, 0.40, 0.08),
            up(m + 0.50, 0.12, 0.17),
            0.008,
        );
        for i in 0..5 {
            self.cup(up(m - 0.30 + i as f32 * 0.15, 0.49, 0.10), false);
        }
        for s in [-0.2, 0.2] {
            self.emitters.push(Emitter {
                kind: Emit::Steam,
                pos: up(m + s, 0.16, 0.20),
                zone: self.b.zone,
                phase: 1,
            });
        }
        // Pastry case: glass on three sides, two shelves, whatever flour there was.
        let mut p = flip * len * 0.18;
        let mut w = (len * 0.24).clamp(0.3, 0.75);
        let blocked = |p: f32| {
            let at = up(p, 0.1, 0.0);
            self.spec.static_boxes.iter().any(|x| {
                let d = (x.center - at).abs() - x.half_extents;
                (x.name.starts_with("item_") || x.name.ends_with("_machine"))
                    && d.y < 0.5
                    && d.x.max(d.z) < 0.6
            })
        };
        // The level says where the buns are.
        let buns = self
            .spec
            .static_boxes
            .iter()
            .find(|x| x.name.ends_with("_buns") && (x.center - c).length() < len + 1.0);
        if let Some(x) = buns {
            p = (x.center - up(0.0, 0.0, 0.0)).dot(up(1.0, 0.0, 0.0) - up(0.0, 0.0, 0.0));
            w = x.half_extents.x.max(x.half_extents.z);
        } else if blocked(p) {
            p = [-0.18f32, 0.45, -0.45, 0.62, -0.62]
                .into_iter()
                .map(|k| flip * len * k)
                .find(|p| !blocked(*p))
                .unwrap_or(p);
        }
        for (s, d) in [(-w, 0.24), (w, 0.24), (-w, -0.2), (w, -0.2)] {
            self.b.bar(
                Surface::Metal,
                0.45,
                up(p + s, 0.0, d),
                up(p + s, 0.48, d),
                0.010,
            );
        }
        for y in [0.01, 0.24, 0.48] {
            self.b.cube(
                Surface::Metal,
                0.50,
                up(p, y, 0.02),
                half(w + 0.01, 0.008, 0.23),
            );
        }
        for (row, y) in [(0, 0.02), (1, 0.25)] {
            let n = (w * 2.0 / 0.15) as i32;
            for i in 0..n {
                let s = p - w + 0.09 + i as f32 * 0.15;
                let bun = self.b.range(0.035, 0.050);
                let (shape, half) = if row == 0 {
                    (Shape::Cylinder, Vec3::new(0.052, bun, 0.052))
                } else {
                    (Shape::Gable, Vec3::new(0.050, bun, 0.060))
                };
                let rot = Quat::from_rotation_y(self.b.f());
                let tone = self.b.range(0.38, 0.62);
                for d in [-0.08, 0.10] {
                    self.b
                        .put(shape, Surface::Sandbag, tone, up(s, y + bun, d), half, rot);
                }
            }
        }
        // Till, tip jar, a stack of saucers, a small plant.
        let mut t = flip * len * 0.66;
        if (t - p).abs() < w + 0.2 {
            t = -p * 0.75;
        }
        self.b.cube(
            Surface::Metal,
            0.26,
            up(t, 0.10, 0.0),
            half(0.17, 0.10, 0.17),
        );
        let slope = Quat::from_rotation_arc(Vec3::Z, out) * Quat::from_rotation_x(-0.5);
        self.b.put(
            Shape::Cube,
            Surface::Pane,
            0.6,
            up(t, 0.25, -0.02),
            Vec3::new(0.15, 0.08, 0.015),
            slope,
        );
        for i in 0..6 {
            self.b.put(
                Shape::Cylinder,
                Surface::China,
                0.82,
                up(-flip * len * 0.10, 0.008 + i as f32 * 0.013, 0.02),
                Vec3::new(0.078, 0.005, 0.078),
                Quat::IDENTITY,
            );
        }
        self.plant(up(flip * len * 0.90, 0.0, 0.05), 0.55);

        let Some(wall) = behind.filter(|f| f.top > 2.2) else {
            return;
        };
        // A shelf box of the level carries the goods on its front, else they go on the wall.
        let board_wall = wall;
        let wall = shelf
            .and_then(|x| {
                sides(x)
                    .into_iter()
                    .find(|f| f.out.dot(board_wall.out) > 0.9)
            })
            .unwrap_or(wall);
        // Shelves with everything that survived, and the board nobody reads: all know the menu.
        let mid = (c - wall.base).dot(wall.along);
        let w = len.min(wall.half_len - 0.1);
        let mid = mid.clamp(-(wall.half_len - w).max(0.0), (wall.half_len - w).max(0.0));
        let rows: &[f32] = if shelf.is_some() {
            &[0.92, 1.30, 1.68, 2.20]
        } else {
            &[1.32, 1.68]
        };
        for &y in rows {
            self.b.cube(
                Surface::Timber,
                0.30,
                wall.at(mid, y, 0.13),
                wall.half(w, 0.018, 0.13),
            );
            let n = (w * 2.0 / 0.17) as i32;
            for i in 0..n {
                let s = mid - w + 0.10 + i as f32 * 0.17;
                let p = wall.at(s, y + 0.018, 0.12);
                match (self.b.f() * 6.0) as i32 {
                    0 | 1 => self.cup(p, false),
                    2 => {
                        self.cup(p, false);
                        self.cup(p + Vec3::Y * 0.088, false);
                    }
                    3 | 4 => {
                        let tall = self.b.range(0.09, 0.14);
                        let tone = self.b.range(0.10, 0.45);
                        for (y, r, hy) in [(tall, 0.036, tall), (tall * 2.0 + 0.03, 0.013, 0.03)] {
                            self.b.put(
                                Shape::Cylinder,
                                Surface::China,
                                tone,
                                p + Vec3::Y * y,
                                Vec3::new(r, hy, r),
                                Quat::IDENTITY,
                            );
                        }
                    }
                    _ => {
                        let tin = self.b.range(0.06, 0.10);
                        self.b.cube(
                            Surface::Metal,
                            0.40,
                            p + Vec3::Y * tin,
                            Vec3::new(0.055, tin, 0.055),
                        );
                    }
                }
            }
        }
        // Seen by the guests over the shelf, tipped neither way.
        let mid = (wall.at(mid, 0.0, 0.0) - board_wall.base).dot(board_wall.along);
        let wall = board_wall;
        let y = if shelf.is_some() {
            wall.top - 0.50
        } else {
            (wall.top - 0.62).min(2.52)
        };
        let hh = 0.40f32.min(wall.top - y - 0.05);
        for (k, s) in [-0.52, 0.52].into_iter().enumerate() {
            let hw = (w * 0.45).min(1.1);
            let p = mid + s * hw * 2.1;
            self.b.cube(
                Surface::Timber,
                0.26,
                wall.at(p, y, 0.02),
                wall.half(hw + 0.04, hh + 0.04, 0.02),
            );
            self.glyph(
                Surface::Sign,
                Glyph::Squiggles,
                0.42 + 0.02 * k as f32,
                wall.at(p, y, 0.05),
                Vec3::new(hw, hh, 0.012),
                wall.turn(),
            );
        }
    }

    pub(super) fn plant(&mut self, at: Vec3, size: f32) {
        self.b.put(
            Shape::Cylinder,
            Surface::Plain,
            0.34,
            at + Vec3::Y * 0.09 * size,
            Vec3::new(0.10, 0.09, 0.10) * size,
            Quat::IDENTITY,
        );
        // Long leaves that bow over at the tip.
        for i in 0..11 {
            let turn = Quat::from_rotation_y(i as f32 * 2.4);
            let lean = self.b.range(0.15, 0.70);
            let len = self.b.range(0.16, 0.27) * size;
            let tone = self.b.range(0.30, 0.50);
            let mut foot = at + Vec3::Y * 0.15 * size;
            for (bend, long, wide) in [(0.0, 1.0, 0.017), (0.75, 0.75, 0.022), (1.35, 0.45, 0.012)]
            {
                let rot = turn * Quat::from_rotation_z(-(lean + bend));
                let half = Vec3::new(0.004 * size, len * long * 0.52, wide * size);
                let c = foot + rot * Vec3::Y * len * long * 0.5;
                self.b.put(Shape::Cube, Surface::Cloth, tone, c, half, rot);
                foot += rot * Vec3::Y * len * long;
            }
        }
    }

    /// One thing on an inner wall. The order repeats, so a small room still shows all of them.
    pub(super) fn wall_piece(&mut self, f: &Face, s: f32, what: u8) {
        match what {
            8.. => self.home_piece(f, s, what),
            0 => {
                // Weapons and umbrellas stand in the same rack. Nobody finds it odd.
                self.b.cube(
                    Surface::Timber,
                    0.24,
                    f.at(s, 0.10, 0.13),
                    f.half(0.62, 0.04, 0.13),
                );
                self.b.cube(
                    Surface::Timber,
                    0.24,
                    f.at(s, 0.96, 0.10),
                    f.half(0.62, 0.03, 0.04),
                );
                for i in 0..7 {
                    let x = s - 0.51 + i as f32 * 0.17;
                    let (a, tip) = (f.at(x, 0.12, 0.17), f.at(x, 0.0, 0.09));
                    if i % 3 == 1 {
                        // Umbrella: furled cloth, thin tip, crooked handle.
                        let b = tip + Vec3::Y * 0.92;
                        self.b.bar(Surface::Metal, 0.14, a, b, 0.008);
                        self.b.bar(
                            Surface::Cloth,
                            0.12,
                            a.lerp(b, 0.12),
                            a.lerp(b, 0.78),
                            0.034,
                        );
                        self.b.cube(
                            Surface::Timber,
                            0.36,
                            b + f.along * 0.03,
                            f.half(0.045, 0.014, 0.014),
                        );
                        continue;
                    }
                    let long = self.b.range(1.45, 1.95);
                    let b = tip + Vec3::Y * long;
                    self.b.bar(Surface::Timber, 0.38, a, b, 0.017);
                    if i % 2 == 0 {
                        // Spear.
                        let blade = Vec3::new(0.034, 0.15, 0.008);
                        let c = b + Vec3::Y * 0.12;
                        self.b
                            .put(Shape::Cube, Surface::Metal, 0.66, c, blade, f.turn());
                    } else {
                        // Hook with an axe blade.
                        let c = b + f.along * 0.09 - Vec3::Y * 0.08;
                        let blade = Vec3::new(0.10, 0.09, 0.010);
                        self.b
                            .put(Shape::Cube, Surface::Metal, 0.60, c, blade, f.turn());
                    }
                }
            }
            1 => {
                // Siren drill: where to run and when.
                self.b.cube(
                    Surface::Timber,
                    0.24,
                    f.at(s, 1.72, 0.012),
                    f.half(0.33, 0.46, 0.010),
                );
                self.sign(f, s, 1.72, 0.028, Glyph::Drill, 0.30, 0.43, 0.66);
            }
            2 => {
                // Coats and hats.
                self.b.cube(
                    Surface::Timber,
                    0.26,
                    f.at(s, 1.78, 0.03),
                    f.half(0.66, 0.05, 0.02),
                );
                for i in 0..5 {
                    let x = s - 0.52 + i as f32 * 0.26;
                    let (a, b) = (f.at(x, 1.77, 0.04), f.at(x, 1.80, 0.13));
                    self.b.bar(Surface::Metal, 0.40, a, b, 0.008);
                    if self.b.chance(0.72) {
                        let long = self.b.range(0.36, 0.52);
                        let tone = self.b.range(0.13, 0.42);
                        let c = f.at(x, 1.74 - long, 0.11);
                        let lean = f.turn() * Quat::from_rotation_z(self.b.range(-0.05, 0.05));
                        let half = Vec3::new(0.115, long, 0.055);
                        self.b.put(Shape::Cube, Surface::Cloth, tone, c, half, lean);
                    } else {
                        let c = f.at(x, 1.80, 0.13);
                        for (y, r, hy) in [(0.0, 0.15, 0.010), (0.05, 0.085, 0.05)] {
                            let half = Vec3::new(r, hy, r * 0.8);
                            self.b.put(
                                Shape::Cylinder,
                                Surface::Cloth,
                                0.22,
                                c + Vec3::Y * y,
                                half,
                                Quat::IDENTITY,
                            );
                        }
                    }
                }
            }
            3 => {
                // Three gouges somebody put a frame around.
                self.mark(f, s, 1.62, Glyph::Claws, 0.42, 0.50, 0.2);
                for (x, y, hw, hh) in [
                    (0.0, 0.56, 0.52, 0.025),
                    (0.0, -0.56, 0.52, 0.025),
                    (-0.5, 0.0, 0.025, 0.56),
                    (0.5, 0.0, 0.025, 0.56),
                ] {
                    self.b.cube(
                        Surface::Timber,
                        0.44,
                        f.at(s + x, 1.62 + y, 0.02),
                        f.half(hw, hh, 0.02),
                    );
                }
                let y = 1.62 - 0.68;
                self.sign(f, s, y + 0.02, 0.012, Glyph::Squiggles, 0.17, 0.08, 0.6);
                self.paper_tone();
            }
            4 => {
                for (x, y, hw, hh) in [
                    (-0.36, 1.86, 0.26, 0.19),
                    (0.26, 1.98, 0.19, 0.25),
                    (0.24, 1.46, 0.24, 0.17),
                    (-0.32, 1.42, 0.17, 0.20),
                ] {
                    self.sign(f, s + x, y, 0.015, Glyph::Picture, hw, hh, 0.66);
                }
            }
            5 => {
                // Shelf with plants and a radio.
                self.b.cube(
                    Surface::Timber,
                    0.30,
                    f.at(s, 1.62, 0.13),
                    f.half(0.62, 0.018, 0.13),
                );
                for x in [-0.44, 0.44] {
                    self.plant(f.at(s + x, 1.638, 0.13), 0.8);
                }
                self.b.cube(
                    Surface::Timber,
                    0.36,
                    f.at(s, 1.76, 0.12),
                    f.half(0.20, 0.12, 0.08),
                );
                self.b.cube(
                    Surface::Cloth,
                    0.14,
                    f.at(s - 0.06, 1.76, 0.205),
                    f.half(0.10, 0.08, 0.006),
                );
            }
            6 => {
                // Clock over a shelter sign with the bell code under it.
                let rim = Quat::from_rotation_arc(Vec3::Y, f.out);
                for (r, d, tone) in [(0.20, 0.02, 0.16), (0.175, 0.032, 0.80)] {
                    let half = Vec3::new(r, 0.02, r);
                    self.b.put(
                        Shape::Cylinder,
                        Surface::China,
                        tone,
                        f.at(s, 2.18, d),
                        half,
                        rim,
                    );
                }
                let c = f.at(s, 2.18, 0.056);
                for (a, l) in [(0.7f32, 0.09), (2.9, 0.14)] {
                    let hand = f.along * a.sin() * l + Vec3::Y * a.cos() * l;
                    self.b.bar(Surface::Metal, 0.05, c, c + hand, 0.007);
                }
                self.sign(f, s, 1.56, 0.015, Glyph::Shelter, 0.24, 0.26, 0.66);
            }
            7 => {
                // Notices: lost cats, patrol lists, a dance on Saturday.
                self.b.cube(
                    Surface::Sandbag,
                    0.36,
                    f.at(s, 1.62, 0.012),
                    f.half(0.56, 0.38, 0.010),
                );
                for i in 0..7 {
                    let x = s - 0.42 + (i % 4) as f32 * 0.28;
                    let y = 1.78 - (i / 4) as f32 * 0.34 + self.b.range(-0.04, 0.04);
                    let lean = f.turn() * Quat::from_rotation_z(self.b.range(-0.12, 0.12));
                    let g = if i == 2 {
                        Glyph::Picture
                    } else {
                        Glyph::Squiggles
                    };
                    let half = Vec3::new(0.095, 0.13, 0.004);
                    let d = 0.028 + 0.002 * i as f32;
                    self.glyph(Surface::Sign, g, 0.68, f.at(x, y, d), half, lean);
                    if i != 2 {
                        self.paper_tone();
                    }
                }
            }
        }
    }

    /// Cloth stripes sloping down to the street, with a cut hem.
    fn striped_awning(&mut self, bx: &StaticBoxSpec, room: Vec3) {
        let (c, h) = (bx.center, bx.half_extents);
        let along_x = h.x >= h.z;
        let away = c - room;
        let out = if along_x {
            Vec3::Z * away.z.signum()
        } else {
            Vec3::X * away.x.signum()
        };
        let along = Vec3::Y.cross(out);
        let (len, deep) = (h.x.max(h.z), h.x.min(h.z));
        let drop = 0.42;
        let slope = (drop / (deep * 2.0)).atan();
        let turn = Quat::from_rotation_y(out.x.atan2(out.z));
        let rot = turn * Quat::from_rotation_x(slope);
        let n = (len * 2.0 / 0.42).round().max(2.0) as i32;
        let w = len / n as f32;
        self.b.tall = true;
        for i in 0..n {
            let s = -len + (2 * i + 1) as f32 * w;
            let tone = if i % 2 == 0 { 0.74 } else { 0.22 };
            self.b.put(
                Shape::Cube,
                Surface::Cloth,
                tone,
                c + along * s,
                Vec3::new(w, 0.010, deep * 1.02),
                rot,
            );
            let hem = c + along * s + out * deep - Vec3::Y * (drop * 0.5 + 0.09);
            self.b.put(
                Shape::Cube,
                Surface::Cloth,
                tone,
                hem,
                Vec3::new(w * 0.98, 0.10, 0.008),
                turn,
            );
        }
        for s in [-len + 0.05, len - 0.05] {
            let (a, b) = (
                c + along * s - out * deep - Vec3::Y * 0.35,
                c + along * s + out * deep - Vec3::Y * drop * 0.5,
            );
            self.b.bar(Surface::Metal, 0.18, a, b, 0.018);
        }
        self.b.tall = false;
    }

    /// Iron bracket and rim around the cup sign.
    fn hanging_sign(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let rim = Vec3::new(h.x + 0.03, 0.03, h.z + 0.03);
        for y in [-h.y - 0.02, h.y + 0.02] {
            self.b.cube(Surface::Metal, 0.14, c + Vec3::Y * y, rim);
        }
        let side = if h.x >= h.z { Vec3::X } else { Vec3::Z };
        for k in [-0.7, 0.7] {
            let p = c + side * (k * h.x.max(h.z)) + Vec3::Y * (h.y + 0.03);
            self.b
                .bar(Surface::Metal, 0.14, p, p + Vec3::Y * 0.25, 0.012);
        }
    }

    /// Bulbs on a slack wire along the terrace. Unlit by day; pale, so never a warning.
    fn string_lights(&mut self, bx: &StaticBoxSpec, panes: Vec3) {
        let (c, h) = (bx.center, bx.half_extents);
        let along_x = h.x >= h.z;
        let along = if along_x { Vec3::X } else { Vec3::Z };
        let away = c - panes;
        let out = if along_x {
            Vec3::Z * away.z.signum()
        } else {
            Vec3::X * away.x.signum()
        };
        let (len, deep) = (h.x.max(h.z), h.x.min(h.z));
        self.b.tall = true;
        let y = 3.15;
        for (d, n) in [(deep - 0.1, 2)] {
            for i in 0..n {
                let a = c + along * (-len + 2.0 * len * i as f32 / n as f32) + out * d;
                let b = c + along * (-len + 2.0 * len * (i + 1) as f32 / n as f32) + out * d;
                let (a, b) = (Vec3::new(a.x, y, a.z), Vec3::new(b.x, y, b.z));
                self.b.wire(a, b, 0.35, 0.007);
                for k in 1..12 {
                    let t = k as f32 / 12.0;
                    let p = a.lerp(b, t) - Vec3::Y * (0.35 * 4.0 * t * (1.0 - t) + 0.05);
                    let bulb = Vec3::new(0.030, 0.040, 0.030);
                    self.b.put(
                        Shape::Cylinder,
                        Surface::Lamp,
                        0.60,
                        p,
                        bulb,
                        Quat::IDENTITY,
                    );
                }
            }
        }
        // Two thin masts at the corners carry it.
        for k in [-1.0, 1.0] {
            let p = c + along * (k * len) + out * (deep - 0.1);
            let foot = Vec3::new(p.x, 0.0, p.z);
            self.b.bar(
                Surface::Metal,
                0.20,
                foot,
                foot + Vec3::Y * (y + 0.1),
                0.026,
            );
        }
        self.b.tall = false;
    }

    /// Beams, and a tin shade on a cord over every table and along the counter.
    fn ceiling(
        &mut self,
        lo: Vec3,
        hi: Vec3,
        tables: &[&StaticBoxSpec],
        counter: Option<&StaticBoxSpec>,
    ) {
        let along_x = hi.x - lo.x > hi.z - lo.z;
        let (from, to) = if along_x { (lo.x, hi.x) } else { (lo.z, hi.z) };
        let n = ((to - from) / 1.9).round().max(1.0) as i32;
        let mid = (lo + hi) * 0.5;
        for i in 0..n {
            let s = from + (i as f32 + 0.5) * (to - from) / n as f32;
            let (c, half) = if along_x {
                let z = (hi.z - lo.z) * 0.5 - 0.02;
                (Vec3::new(s, hi.y - 0.08, mid.z), Vec3::new(0.07, 0.08, z))
            } else {
                let x = (hi.x - lo.x) * 0.5 - 0.02;
                (Vec3::new(mid.x, hi.y - 0.08, s), Vec3::new(x, 0.08, 0.07))
            };
            self.b.cube(Surface::Timber, 0.26, c, half);
        }
        let mut spots: Vec<Vec3> = tables
            .iter()
            .map(|t| t.center)
            .filter(|p| p.x > lo.x && p.x < hi.x && p.z > lo.z && p.z < hi.z)
            .collect();
        if let Some(c) = counter {
            let h = c.half_extents;
            let side = if h.x >= h.z {
                Vec3::X * h.x
            } else {
                Vec3::Z * h.z
            };
            for k in [-0.6, 0.0, 0.6] {
                spots.push(c.center + side * k);
            }
        }
        for p in spots {
            let y = 2.12f32.min(hi.y - 0.5);
            let at = Vec3::new(p.x, y, p.z);
            self.pendant(at, hi.y);
        }
    }
}
