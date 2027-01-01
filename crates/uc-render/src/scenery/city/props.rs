//! Things that arrive as plain boxes of the right size and are drawn as what they are:
//! vehicles, road blocks, tram stops, village houses, carriages. Everything stays inside its
//! box (roofs and wires above it aside), because the box is what the hero bumps into.

use super::*;

/// Local frame of a box: x runs along its long side, y up from its foot, z across.
pub(super) struct Frame {
    pub(super) foot: Vec3,
    pub(super) turn: Quat,
    /// Half length, full height, half width.
    pub(super) l: f32,
    pub(super) h: f32,
    pub(super) w: f32,
    tone: f32,
}

impl Frame {
    pub(super) fn new(b: &StaticBoxSpec, flip: bool) -> Self {
        let h = b.half_extents;
        let quarter = if h.x >= h.z {
            0.0
        } else {
            std::f32::consts::FRAC_PI_2
        };
        let half_turn = if flip { std::f32::consts::PI } else { 0.0 };
        Self {
            foot: b.center - Vec3::Y * h.y,
            turn: Quat::from_rotation_y(quarter + half_turn),
            l: h.x.max(h.z),
            h: h.y * 2.0,
            w: h.x.min(h.z),
            tone: luma(b.base_color),
        }
    }

    /// Fractions of length and width, metres of height.
    fn at(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.foot + self.turn * Vec3::new(x * self.l, y, z * self.w)
    }
}

impl City<'_> {
    pub(super) fn prop(&mut self, bx: &StaticBoxSpec, part: Part) {
        let flip = self.b.chance(0.5);
        let r = Frame::new(bx, flip);
        match part {
            Part::Vehicle => {
                let name = bx.name.as_str();
                if name.contains("tram") {
                    self.tram(&r);
                } else if name.contains("truck") {
                    self.truck(&r);
                } else if name.contains("ambulance") {
                    self.van(&r);
                } else if name.contains("tractor") {
                    self.tractor(&r);
                } else {
                    self.car(&r);
                }
            }
            Part::Barrier => self.jersey(&r, bx),
            Part::Tanktrap => self.tank_trap(&r),
            Part::Sandbags => self.sandbags(&r),
            Part::Kiosk => self.kiosk(bx),
            Part::Tramstop => self.tram_stop(&r),
            Part::Dumpster => self.dumpster(bx),
            Part::Drum => self.drum_fire(r.foot),
            Part::Mast if bx.name.contains("water") => self.water_tower(&r),
            Part::Mast if bx.name.contains("floodlight") => self.light_mast(bx, &r),
            Part::Mast if bx.name.contains("bellfolk") => self.bell_tower(&r),
            Part::Mast => self.mast(&r),
            Part::House => self.house(bx, &r),
            Part::Carriage => self.carriage(&r),
            Part::Greenhouse => self.greenhouse(bx, &r),
            Part::Gateway => self.gateway(bx),
            Part::Gantry => self.steel_leg(bx),
            Part::Underpass => self.underpass(bx),
            Part::Post => self.post(bx, &r),
            Part::Bunk => self.bunk(&r),
            Part::Hatch => self.hatch(bx),
            _ => {}
        }
    }

    /// Box given in fractions of length and width and metres of height.
    #[allow(clippy::too_many_arguments)]
    fn slab(
        &mut self,
        r: &Frame,
        s: Surface,
        tone: f32,
        x: f32,
        y: (f32, f32),
        z: f32,
        hx: f32,
        hz: f32,
    ) {
        self.b.put(
            Shape::Cube,
            s,
            tone,
            r.at(x, (y.0 + y.1) * 0.5, z),
            Vec3::new(hx * r.l, (y.1 - y.0) * 0.5, hz * r.w),
            r.turn,
        );
    }

    fn wheels(&mut self, r: &Frame, xs: &[f32], radius: f32) {
        let rot = r.turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        for x in xs {
            for z in [-1.0f32, 1.0] {
                let c = r.at(*x, radius, z * 0.90);
                for (s, tone, k, t) in [
                    (Surface::Cloth, 0.07, 1.0f32, 0.11f32),
                    (Surface::Metal, 0.26, 0.55, 0.125),
                ] {
                    let half = Vec3::new(radius * k, t.min(r.w * 0.14), radius * k);
                    self.b.put(Shape::Cylinder, s, tone, c, half, rot);
                }
            }
        }
    }

    fn tram(&mut self, r: &Frame) {
        let top = r.h * 0.92;
        let (sill, head) = (r.h * 0.44, r.h * 0.78);
        self.slab(r, Surface::Metal, 0.10, 0.0, (0.12, 0.55), 0.0, 0.88, 0.80);
        self.wheels(r, &[-0.68, -0.52, 0.52, 0.68], 0.33);
        self.slab(
            r,
            Surface::CarPaint,
            0.30,
            0.0,
            (0.45, sill),
            0.0,
            0.985,
            0.97,
        );
        self.slab(r, Surface::Pane, 0.6, 0.0, (sill, head), 0.0, 0.970, 0.93);
        self.slab(
            r,
            Surface::CarPaint,
            0.40,
            0.0,
            (head, top),
            0.0,
            0.985,
            0.97,
        );
        self.slab(
            r,
            Surface::Metal,
            0.24,
            0.0,
            (top, top + 0.10),
            0.0,
            0.95,
            0.80,
        );
        // Window posts, two doors on each side, stripe under the windows.
        let n = (r.l * 2.0 / 1.35).round().max(2.0) as i32;
        for i in 0..=n {
            let x = -0.965 + 1.93 * i as f32 / n as f32;
            self.slab(
                r,
                Surface::CarPaint,
                0.36,
                x,
                (sill, head),
                0.0,
                0.07 / r.l,
                0.955,
            );
        }
        self.slab(
            r,
            Surface::CarPaint,
            0.52,
            0.0,
            (sill - 0.16, sill),
            0.0,
            0.990,
            0.98,
        );
        for x in [-0.55, 0.32] {
            self.slab(
                r,
                Surface::SteelDoor,
                0.30,
                x,
                (0.42, head),
                0.0,
                0.62 / r.l,
                0.985,
            );
        }
        for x in [-0.99, 0.99] {
            self.slab(r, Surface::Metal, 0.16, x, (0.40, 0.66), 0.0, 0.01, 0.75);
            for z in [-0.62, 0.62] {
                self.slab(r, Surface::Pane, 1.4, x, (0.86, 1.06), z, 0.012, 0.09);
            }
        }
        self.b.tall = true;
        self.slab(
            r,
            Surface::Metal,
            0.24,
            -0.35,
            (top + 0.10, top + 0.32),
            0.0,
            0.16,
            0.45,
        );
        // Pantograph, folded half way.
        for z in [-0.4, 0.4] {
            let (a, k, c) = (
                r.at(0.10, top + 0.1, z),
                r.at(0.26, top + 0.75, z),
                r.at(0.12, top + 1.45, z),
            );
            self.b.bar(Surface::Metal, 0.12, a, k, 0.03);
            self.b.bar(Surface::Metal, 0.12, k, c, 0.022);
        }
        let (a, c) = (r.at(0.12, top + 1.45, -0.75), r.at(0.12, top + 1.45, 0.75));
        self.b.bar(Surface::Metal, 0.12, a, c, 0.03);
        self.b.tall = false;
    }

    fn truck(&mut self, r: &Frame) {
        let deck = r.h * 0.40;
        self.slab(
            r,
            Surface::Metal,
            0.10,
            -0.05,
            (0.50, 0.75),
            0.0,
            0.93,
            0.45,
        );
        self.wheels(r, &[-0.72, -0.42, 0.62], (r.h * 0.19).min(0.55));
        // Bonnet, cab, canvas on hoops.
        self.slab(
            r,
            Surface::CarPaint,
            0.24,
            0.80,
            (0.60, r.h * 0.52),
            0.0,
            0.18,
            0.66,
        );
        self.slab(
            r,
            Surface::CarPaint,
            0.24,
            0.66,
            (0.55, 0.95),
            0.0,
            0.22,
            0.96,
        );
        self.slab(
            r,
            Surface::Metal,
            0.15,
            0.985,
            (0.55, 0.80),
            0.0,
            0.012,
            0.95,
        );
        self.slab(
            r,
            Surface::CarPaint,
            0.26,
            0.42,
            (0.70, r.h * 0.82),
            0.0,
            0.18,
            0.90,
        );
        self.slab(
            r,
            Surface::Pane,
            0.5,
            0.42,
            (r.h * 0.56, r.h * 0.76),
            0.0,
            0.186,
            0.80,
        );
        self.slab(
            r,
            Surface::Pane,
            0.5,
            0.43,
            (r.h * 0.56, r.h * 0.76),
            0.0,
            0.12,
            0.915,
        );
        self.slab(
            r,
            Surface::Timber,
            0.24,
            -0.38,
            (deck, deck + 0.55),
            0.0,
            0.60,
            0.97,
        );
        self.slab(
            r,
            Surface::Cloth,
            0.27,
            -0.38,
            (deck + 0.55, r.h * 0.88),
            0.0,
            0.59,
            0.94,
        );
        self.slab(
            r,
            Surface::Cloth,
            0.30,
            -0.38,
            (r.h * 0.88, r.h * 0.96),
            0.0,
            0.585,
            0.72,
        );
        for i in 0..5 {
            let x = -0.94 + i as f32 * 0.28;
            self.slab(
                r,
                Surface::Cloth,
                0.21,
                x,
                (deck + 0.5, r.h * 0.90),
                0.0,
                0.035 / r.l,
                0.965,
            );
        }
        for z in [-0.72, 0.72] {
            self.slab(r, Surface::Pane, 1.4, 0.985, (0.92, 1.14), z, 0.012, 0.11);
        }
    }

    pub(super) fn van(&mut self, r: &Frame) {
        let waist = r.h * 0.56;
        self.wheels(r, &[-0.60, 0.62], (r.h * 0.17).min(0.42));
        self.slab(
            r,
            Surface::CarPaint,
            0.50,
            0.0,
            (0.35, waist),
            0.0,
            0.98,
            0.95,
        );
        self.slab(
            r,
            Surface::CarPaint,
            0.54,
            -0.10,
            (waist, r.h * 0.90),
            0.0,
            0.86,
            0.90,
        );
        self.slab(
            r,
            Surface::CarPaint,
            0.48,
            -0.10,
            (r.h * 0.90, r.h * 0.97),
            0.0,
            0.82,
            0.76,
        );
        self.slab(
            r,
            Surface::Pane,
            0.5,
            0.46,
            (waist + 0.05, r.h * 0.84),
            0.0,
            0.315,
            0.80,
        );
        self.slab(
            r,
            Surface::Pane,
            0.5,
            0.50,
            (waist + 0.05, r.h * 0.84),
            0.0,
            0.20,
            0.915,
        );
        self.slab(r, Surface::Metal, 0.16, 0.0, (0.38, 0.56), 0.0, 1.0, 0.86);
        for z in [-1.0f32, 1.0] {
            let turn =
                r.turn * Quat::from_rotation_y(if z > 0.0 { 0.0 } else { std::f32::consts::PI });
            let half = Vec3::new(0.30, 0.30, 0.008);
            let c = r.at(-0.35, r.h * 0.66, z * 0.92);
            self.glyph(Surface::Sign, Glyph::Cross, 0.62, c, half, turn);
        }
        // The lamp on the roof is off: this one is not going anywhere.
        self.slab(
            r,
            Surface::Pane,
            1.0,
            0.15,
            (r.h * 0.97, r.h * 0.97 + 0.14),
            0.0,
            0.04,
            0.12,
        );
    }

    fn car(&mut self, r: &Frame) {
        let waist = r.h * 0.60;
        self.slab(r, Surface::Metal, 0.08, 0.0, (0.16, 0.34), 0.0, 0.90, 0.80);
        self.wheels(r, &[-0.62, 0.62], (r.h * 0.22).min(0.33));
        self.slab(
            r,
            Surface::CarPaint,
            0.34,
            0.0,
            (0.30, waist),
            0.0,
            0.985,
            0.95,
        );
        self.slab(
            r,
            Surface::Pane,
            0.4,
            -0.10,
            (waist, r.h * 0.92),
            0.0,
            0.42,
            0.80,
        );
        self.slab(
            r,
            Surface::CarPaint,
            0.36,
            -0.10,
            (r.h * 0.90, r.h * 0.98),
            0.0,
            0.38,
            0.80,
        );
        for x in [-0.50, -0.10, 0.30] {
            for z in [-0.80, 0.80] {
                let lean = if x < -0.3 {
                    0.10
                } else if x > 0.2 {
                    -0.10
                } else {
                    0.0
                };
                let (a, c) = (r.at(x, waist, z), r.at(x + lean, r.h * 0.94, z));
                self.b.bar(Surface::CarPaint, 0.34, a, c, 0.035);
            }
        }
        for x in [-0.985, 0.985] {
            self.slab(r, Surface::Metal, 0.20, x, (0.32, 0.46), 0.0, 0.015, 0.98);
            for z in [-0.72, 0.72] {
                self.slab(r, Surface::Pane, 1.3, x, (0.52, 0.66), z, 0.008, 0.14);
            }
        }
        if self.b.chance(0.5) {
            // Bonnet left open after somebody took the engine.
            let rot = r.turn * Quat::from_rotation_z(0.75);
            let c = r.at(0.58, waist + 0.22, 0.0);
            let half = Vec3::new(0.30 * r.l, 0.015, 0.82 * r.w);
            self.b
                .put(Shape::Cube, Surface::CarPaint, 0.34, c, half, rot);
        }
    }

    fn tractor(&mut self, r: &Frame) {
        let rot = r.turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let big = (r.h * 0.33).min(r.l * 0.45);
        for (x, rad) in [(-0.50, big), (0.68, big * 0.55)] {
            for z in [-0.80, 0.80] {
                let c = r.at(x, rad, z);
                let half = Vec3::new(rad, r.w * 0.19, rad);
                self.b
                    .put(Shape::Cylinder, Surface::Cloth, 0.07, c, half, rot);
                let hub = Vec3::new(rad * 0.55, r.w * 0.20, rad * 0.55);
                self.b
                    .put(Shape::Cylinder, Surface::Metal, 0.30, c, hub, rot);
            }
        }
        self.slab(
            r,
            Surface::CarPaint,
            0.28,
            0.42,
            (r.h * 0.26, r.h * 0.56),
            0.0,
            0.52,
            0.34,
        );
        self.slab(
            r,
            Surface::Metal,
            0.12,
            0.95,
            (r.h * 0.28, r.h * 0.54),
            0.0,
            0.03,
            0.30,
        );
        self.slab(
            r,
            Surface::CarPaint,
            0.26,
            -0.45,
            (r.h * 0.30, r.h * 0.46),
            0.0,
            0.40,
            0.55,
        );
        self.slab(
            r,
            Surface::Cloth,
            0.14,
            -0.62,
            (r.h * 0.46, r.h * 0.66),
            0.0,
            0.05,
            0.30,
        );
        for x in [-0.82, -0.10] {
            for z in [-0.55, 0.55] {
                let (a, c) = (r.at(x, r.h * 0.44, z), r.at(x, r.h * 0.96, z));
                self.b.bar(Surface::Metal, 0.16, a, c, 0.025);
            }
        }
        self.slab(
            r,
            Surface::Corrugated,
            0.28,
            -0.46,
            (r.h * 0.95, r.h * 0.98),
            0.0,
            0.48,
            0.70,
        );
        let (a, c) = (r.at(0.5, r.h * 0.55, 0.2), r.at(0.5, r.h * 0.88, 0.2));
        self.b.bar(Surface::Metal, 0.12, a, c, 0.035);
    }

    /// Road block with the usual foot, slope and narrow head.
    fn jersey(&mut self, r: &Frame, bx: &StaticBoxSpec) {
        let n = (r.l / 1.3).round().max(1.0) as i32;
        let hx = 1.0 / n as f32;
        for i in 0..n {
            let x = -1.0 + (2 * i + 1) as f32 * hx;
            let gap = hx - 0.012 / r.l;
            let tone = r.tone * self.b.range(0.85, 1.2);
            self.slab(
                r,
                Surface::Concrete,
                tone,
                x,
                (0.0, r.h * 0.22),
                0.0,
                gap,
                1.0,
            );
            for z in [-1.0f32, 1.0] {
                // Sloping cheek between foot and head.
                let (y0, y1) = (r.h * 0.20, r.h * 0.48);
                let (z0, z1) = (r.w * 0.96, r.w * 0.48);
                let tilt = ((z0 - z1) / (y1 - y0)).atan() * -z;
                let c = r.foot
                    + r.turn * Vec3::new(x * r.l, (y0 + y1) * 0.5, z * ((z0 + z1) * 0.5 - 0.03));
                let half = Vec3::new(gap * r.l, (y1 - y0).hypot(z0 - z1) * 0.5, 0.035);
                let rot = r.turn * Quat::from_rotation_x(tilt);
                self.b
                    .put(Shape::Cube, Surface::Concrete, tone, c, half, rot);
            }
            self.slab(
                r,
                Surface::Concrete,
                tone,
                x,
                (r.h * 0.2, r.h),
                0.0,
                gap,
                0.48,
            );
        }
        for f in faces(bx) {
            let s = self.b.range(-0.5, 0.5) * f.half_len;
            let mut side = f;
            side.base -= f.out * (r.w * 0.52 - 0.004);
            if self.b.chance(0.5) {
                let half = Vec3::new(f.half_len.min(0.9), r.h * 0.10, 0.008);
                self.glyph(
                    Surface::Sign,
                    Glyph::Hazard,
                    0.60,
                    side.at(0.0, r.h * 0.84, 0.006),
                    half,
                    f.turn(),
                );
            } else if r.h > 0.7 {
                self.mark(&side, s, r.h * 0.72, Glyph::Number, 0.17, 0.17, 0.72);
            }
        }
    }

    /// Stacked bags, each course laid over the joints of the one below.
    fn sandbags(&mut self, r: &Frame) {
        let courses = (r.h / 0.20).round().max(1.0) as i32;
        let up = r.h / courses as f32;
        let n = (r.l * 2.0 / 0.58).round().max(1.0) as i32;
        let long = 1.0 / n as f32;
        let core = ((r.w - 0.14) / r.w).max(0.3);
        self.slab(
            r,
            Surface::Sandbag,
            0.16,
            0.0,
            (0.0, r.h - 0.08),
            0.0,
            0.94,
            core,
        );
        let rot = r.turn * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let deep = (r.w * 0.5).min(0.19);
        for i in 0..courses {
            let odd = i % 2 == 1;
            for k in 0..n + i32::from(odd) {
                let x = (-1.0 + (2 * k + 1) as f32 * long - if odd { long } else { 0.0 })
                    .clamp(-1.0 + long * 0.9, 1.0 - long * 0.9);
                let top = i == courses - 1;
                for z in [-1.0f32, 0.0, 1.0] {
                    if z == 0.0 && (!top || r.w < 0.3) {
                        continue;
                    }
                    let c = r.at(x, (i as f32 + 0.5) * up, z * (r.w - deep) / r.w);
                    let half = Vec3::new(up * 0.58, long * r.l * 0.95, deep);
                    let tone = r.tone * self.b.range(0.75, 1.15);
                    let lean = Quat::from_rotation_y(self.b.range(-0.06, 0.06));
                    self.b
                        .put(Shape::Cylinder, Surface::Cloth, tone, c, half, lean * rot);
                }
            }
        }
    }

    /// Three crossed girders. Some have become flower stands.
    fn tank_trap(&mut self, r: &Frame) {
        let c = r.at(0.0, r.h * 0.5, 0.0);
        let (x, y, z) = (r.l * 0.93, r.h * 0.5, r.w * 0.93);
        for d in [
            Vec3::new(x, y, z),
            Vec3::new(-x, y, z * 0.7),
            Vec3::new(x * 0.1, y, -z),
        ] {
            let d = r.turn * d;
            self.b
                .bar(Surface::Girder, 0.22, c - d, c + d * 0.94, 0.085);
        }
        self.b.cube(Surface::Metal, 0.17, c, Vec3::splat(0.17));
        if self.b.chance(0.35) {
            for _ in 0..3 {
                let at =
                    c + r.turn * Vec3::new(self.b.range(-0.3, 0.3), 0.30, self.b.range(-0.3, 0.3));
                let rot = tumble(self.b.f() * 6.0, self.b.f(), self.b.f());
                self.b.put(
                    Shape::Cylinder,
                    Surface::Metal,
                    0.30,
                    at,
                    Vec3::new(0.09, 0.09, 0.09),
                    Quat::IDENTITY,
                );
                self.b.put(
                    Shape::Cube,
                    Surface::Grass,
                    0.32,
                    at + Vec3::Y * 0.17,
                    Vec3::splat(0.10),
                    rot,
                );
            }
        }
    }

    fn kiosk(&mut self, bx: &StaticBoxSpec) {
        for f in sides(bx) {
            for s in [-1.0, 1.0] {
                self.b.cube(
                    Surface::Metal,
                    0.17,
                    f.at(s * (f.half_len - 0.04), f.top * 0.5, 0.01),
                    f.half(0.05, f.top * 0.5, 0.025),
                );
            }
            if !self.open(&f, 0.0) || f.half_len < 0.7 {
                continue;
            }
            let hw = f.half_len * 0.72;
            self.b.cube(
                Surface::Shutter,
                0.34,
                f.at(0.0, 1.55, 0.02),
                f.half(hw, 0.45, 0.02),
            );
            self.b.cube(
                Surface::Timber,
                0.30,
                f.at(0.0, 1.06, 0.10),
                f.half(hw + 0.08, 0.03, 0.12),
            );
            self.mark(&f, 0.0, 0.55, Glyph::Number, 0.22, 0.22, 0.7);
        }
        let f = sides(bx)[0];
        self.b.cube(
            Surface::Corrugated,
            0.26,
            f.at(0.0, f.top + 0.05, -f.thick * 0.5),
            f.half(f.half_len + 0.22, 0.05, f.thick * 0.5 + 0.22),
        );
    }

    /// Glazed shelter with a bench across its whole width.
    fn tram_stop(&mut self, r: &Frame) {
        self.slab(
            r,
            Surface::Metal,
            0.24,
            0.0,
            (r.h - 0.12, r.h),
            0.0,
            1.0,
            1.0,
        );
        self.slab(r, Surface::Concrete, 0.36, 0.0, (0.0, 0.06), 0.0, 1.0, 1.0);
        let n = (r.l / 0.9).round().max(1.0) as i32;
        for i in 0..=n {
            let x = -0.96 + 1.92 * i as f32 / n as f32;
            self.slab(
                r,
                Surface::Metal,
                0.18,
                x,
                (0.0, r.h - 0.1),
                -0.92,
                0.04 / r.l,
                0.05,
            );
        }
        for x in [-0.96, 0.96] {
            self.slab(
                r,
                Surface::Metal,
                0.18,
                x,
                (0.0, r.h - 0.1),
                0.90,
                0.04 / r.l,
                0.05,
            );
            // Clear glass: only its lower rail and the white safety band can be seen.
            for (tone, lo, hi) in [(0.20, 0.33, 0.38), (0.86, 1.08, 1.20)] {
                let surface = if tone > 0.5 {
                    Surface::Plain
                } else {
                    Surface::Metal
                };
                self.slab(r, surface, tone, x, (lo, hi), 0.0, 0.008 / r.l, 0.84);
            }
        }
        for (surface, tone, lo, hi) in [
            (Surface::Metal, 0.20, 0.33, 0.38),
            (Surface::Plain, 0.86, 1.08, 1.20),
            (Surface::Metal, 0.20, r.h - 0.44, r.h - 0.38),
        ] {
            self.slab(r, surface, tone, 0.0, (lo, hi), -0.92, 0.94, 0.012);
        }
        // Timetable in one of the bays.
        let at = r.at(0.60, 1.52, -0.89);
        self.glyph(
            Surface::Sign,
            Glyph::Bus,
            0.88,
            at,
            Vec3::new(0.26, 0.28, 0.012),
            r.turn,
        );
        for (y, z) in [(0.46, 0.0), (0.46, 0.30), (0.78, -0.55)] {
            self.slab(r, Surface::Timber, 0.30, 0.0, (y, y + 0.05), z, 0.86, 0.13);
        }
        for x in [-0.7, 0.0, 0.7] {
            self.slab(
                r,
                Surface::Metal,
                0.16,
                x,
                (0.0, 0.46),
                0.15,
                0.03 / r.l,
                0.22,
            );
        }
        let half = Vec3::new(0.30, 0.30, 0.012);
        let c = r.at(0.0, r.h + 0.32, 0.9);
        self.glyph(Surface::Sign, Glyph::Bus, 0.62, c, half, r.turn);
    }

    /// Lattice mast with loudspeakers all the way up: the siren of the city.
    fn mast(&mut self, r: &Frame) {
        let foot = r.w.min(r.l);
        let at = |k: f32, x: f32, z: f32| {
            let half = foot * (1.0 - 0.78 * k);
            r.foot + r.turn * Vec3::new(x * half, r.h * k, z * half)
        };
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for (x, z) in corners {
            self.b.cube(
                Surface::Concrete,
                0.40,
                at(0.0, x * 0.9, z * 0.9) + Vec3::Y * 0.4,
                Vec3::splat(0.4),
            );
        }
        let n = (r.h / 2.6).round().max(3.0) as i32;
        self.b.tall = true;
        for i in 0..n {
            let (k0, k1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            for j in 0..4 {
                let ((x0, z0), (x1, z1)) = (corners[j], corners[(j + 1) % 4]);
                self.b
                    .bar(Surface::Metal, 0.22, at(k0, x0, z0), at(k1, x0, z0), 0.085);
                self.b
                    .bar(Surface::Metal, 0.20, at(k1, x0, z0), at(k1, x1, z1), 0.05);
                let (a, c) = if i % 2 == 0 {
                    (at(k0, x0, z0), at(k1, x1, z1))
                } else {
                    (at(k0, x1, z1), at(k1, x0, z0))
                };
                self.b.bar(Surface::Metal, 0.20, a, c, 0.045);
            }
            if i > 1 && i % 3 == 0 {
                let c = at(k1, 0.0, 0.0);
                let reach = foot * (1.0 - 0.78 * k1);
                self.b.cube(
                    Surface::Metal,
                    0.17,
                    c,
                    Vec3::new(reach + 0.5, 0.04, reach + 0.5),
                );
                for q in 0..4 {
                    let turn = Quat::from_rotation_y(q as f32 * std::f32::consts::FRAC_PI_2);
                    let rot = turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
                    for (d, rad) in [(0.35, 0.16), (0.62, 0.30), (0.90, 0.46)] {
                        self.b.put(
                            Shape::Cylinder,
                            Surface::Metal,
                            0.27,
                            c + turn * Vec3::new(0.0, 0.62, reach + d),
                            Vec3::new(rad, 0.15, rad),
                            rot,
                        );
                    }
                }
            }
        }
        let top = r.foot + Vec3::Y * r.h;
        self.b
            .bar(Surface::Metal, 0.17, top, top + Vec3::Y * 5.0, 0.06);
        self.beacon(top + Vec3::Y * 5.0, 0.32);
        for (x, z) in [(-1.0, -1.0), (1.0, 1.0)] {
            self.beacon(at(0.55, x * 1.1, z * 1.1), 0.22);
        }
        self.b.tall = false;
    }

    // ---- villages ----

    /// Cottage of brick or sheet iron under a patched pitched roof.
    fn house(&mut self, bx: &StaticBoxSpec, r: &Frame) {
        for f in sides(bx) {
            let seen = (-2..=2).any(|k| self.open(&f, k as f32 * 0.45 * f.half_len));
            if !seen {
                continue;
            }
            let free = self.free(f.at(0.0, 0.0, 0.0), 0.3);
            if free && self.open(&f, 0.0) && f.half_len > 1.6 && self.b.chance(0.55) {
                self.b.cube(
                    Surface::SteelDoor,
                    0.30,
                    f.at(0.0, 1.0, 0.012),
                    f.half(0.46, 1.0, 0.02),
                );
                self.b.cube(
                    Surface::Timber,
                    0.26,
                    f.at(0.0, 2.06, 0.025),
                    f.half(0.56, 0.06, 0.035),
                );
                if bx.name.contains("hush") {
                    // Felt, so that it closes without a sound.
                    self.b.cube(
                        Surface::Cloth,
                        0.40,
                        f.at(0.0, 1.0, 0.045),
                        f.half(0.50, 0.98, 0.014),
                    );
                }
            }
            for s in [-0.62, 0.62] {
                let x = s * f.half_len;
                if f.half_len < 1.6 && s < 0.0 || self.b.chance(0.25) {
                    continue;
                }
                let y = 1.45f32.min(f.top - 0.75);
                let lit = self.b.chance(0.22);
                let (glass, tone) = if lit {
                    (Surface::Lamp, 0.10)
                } else {
                    (Surface::Pane, 0.5)
                };
                self.b
                    .cube(glass, tone, f.at(x, y, 0.005), f.half(0.42, 0.42, 0.012));
                for k in [-0.3, -0.1, 0.1, 0.3] {
                    self.b.cube(
                        Surface::Metal,
                        0.13,
                        f.at(x + k, y, 0.05),
                        f.half(0.011, 0.44, 0.011),
                    );
                }
                for y in [y - 0.46, y + 0.46] {
                    self.b.cube(
                        Surface::Timber,
                        0.32,
                        f.at(x, y, 0.03),
                        f.half(0.50, 0.045, 0.045),
                    );
                }
            }
        }
        self.b.tall = true;
        let rise = r.w * 0.42;
        let quarter = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let tone = self.b.range(0.20, 0.36);
        self.b.put(
            Shape::Gable,
            Surface::Corrugated,
            tone,
            r.at(0.0, r.h + rise, 0.0),
            Vec3::new(r.w + 0.28, rise, r.l + 0.22),
            r.turn * quarter,
        );
        // Newer sheets nailed over the leaks, a solar panel, a dish, a stove pipe.
        let slope = (rise / (r.w + 0.28)).atan();
        for i in 0..3 {
            let side = if self.b.chance(0.5) { 1.0f32 } else { -1.0 };
            let x = self.b.range(-0.75, 0.75);
            let solar = i == 0 && self.b.chance(0.45);
            let c = r.foot
                + r.turn * Vec3::new(x * r.l, r.h + rise * 1.0 + 0.035, side * (r.w + 0.28) * 0.5);
            let rot = r.turn * Quat::from_rotation_x(slope * side);
            let (s, tone, half) = if solar {
                (Surface::Pane, 0.9, Vec3::new(0.85, 0.03, r.w * 0.36))
            } else {
                (
                    Surface::Metal,
                    self.b.range(0.24, 0.42),
                    Vec3::new(0.55, 0.012, r.w * 0.30),
                )
            };
            self.b.put(Shape::Cube, s, tone, c, half, rot);
        }
        let x = self.b.range(-0.6, 0.6);
        self.stove_pipe(r.at(x, r.h + rise * 1.2, 0.35), rise * 0.8 + 0.7);
        let f = sides(bx)[(self.b.f() * 3.9) as usize];
        self.dish(&f, f.half_len * 0.75, f.top - 0.35);
        self.b.tall = false;
    }

    fn stove_pipe(&mut self, foot: Vec3, h: f32) {
        let half = Vec3::new(0.075, h * 0.5, 0.075);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.17,
            foot + Vec3::Y * (h * 0.5),
            half,
            Quat::IDENTITY,
        );
        let cap = Vec3::new(0.14, 0.02, 0.14);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.15,
            foot + Vec3::Y * (h + 0.08),
            cap,
            Quat::IDENTITY,
        );
    }

    /// Railway carriage people moved into.
    fn carriage(&mut self, r: &Frame) {
        let (sill, head) = (r.h * 0.46, r.h * 0.70);
        self.slab(r, Surface::Metal, 0.12, 0.0, (0.45, 0.80), 0.0, 0.99, 0.86);
        self.wheels(r, &[-0.80, -0.62, 0.62, 0.80], 0.45);
        self.slab(
            r,
            Surface::CarPaint,
            r.tone,
            0.0,
            (0.75, r.h * 0.88),
            0.0,
            0.985,
            0.95,
        );
        self.slab(
            r,
            Surface::Metal,
            0.22,
            0.0,
            (r.h * 0.88, r.h * 0.96),
            0.0,
            1.0,
            0.86,
        );
        self.slab(
            r,
            Surface::Metal,
            0.20,
            0.0,
            (r.h * 0.96, r.h),
            0.0,
            0.99,
            0.55,
        );
        let n = (r.l * 2.0 / 1.7).round().max(2.0) as i32;
        for i in 0..n {
            let x = -0.90 + 1.80 * (i as f32 + 0.5) / n as f32;
            for z in [-0.955f32, 0.955] {
                let r0 = self.b.f();
                let (s, tone) = if r0 < 0.18 {
                    (Surface::Lamp, 0.10)
                } else if r0 < 0.45 {
                    (Surface::Timber, 0.30)
                } else {
                    (Surface::Pane, 0.5)
                };
                self.slab(r, s, tone, x, (sill, head), z, 0.50 / r.l, 0.012);
                self.slab(
                    r,
                    Surface::Metal,
                    0.3,
                    x,
                    (sill - 0.05, sill),
                    z,
                    0.56 / r.l,
                    0.03,
                );
            }
        }
        for x in [-0.45, 0.4] {
            let half_width = 0.45 / r.l;
            self.slab(
                r,
                Surface::SteelDoor,
                0.26,
                x,
                (0.80, r.h * 0.80),
                0.0,
                half_width,
                0.975,
            );
        }
        self.b.tall = true;
        for x in [-0.6, 0.55] {
            self.stove_pipe(r.at(x, r.h - 0.05, 0.3), 0.9);
        }
        // The ladder comes up at dusk and spends the night on the roof.
        for z in [-0.20, 0.10] {
            let (a, c) = (r.at(-0.35, r.h + 0.06, z), r.at(0.35, r.h + 0.06, z));
            self.b.bar(Surface::Timber, 0.34, a, c, 0.03);
        }
        let rungs = (r.l * 0.7 / 0.35) as i32;
        for i in 1..rungs {
            let x = -0.35 + 0.7 * i as f32 / rungs as f32;
            let (a, c) = (r.at(x, r.h + 0.06, -0.20), r.at(x, r.h + 0.06, 0.10));
            self.b.bar(Surface::Timber, 0.32, a, c, 0.018);
        }
        self.b.tall = false;
    }

    /// Car windows of every size in a steel frame.
    fn greenhouse(&mut self, bx: &StaticBoxSpec, r: &Frame) {
        for f in sides(bx) {
            let n = (f.half_len * 2.0 / 0.95).round().max(1.0) as i32;
            for i in 0..=n {
                let s = -f.half_len + f.half_len * 2.0 * i as f32 / n as f32;
                self.b.cube(
                    Surface::Metal,
                    0.24,
                    f.at(s, f.top * 0.5, 0.0),
                    f.half(0.03, f.top * 0.5, 0.03),
                );
            }
            for y in [0.12, f.top * 0.55, f.top] {
                self.b.cube(
                    Surface::Metal,
                    0.24,
                    f.at(0.0, y, 0.0),
                    f.half(f.half_len, 0.03, 0.03),
                );
            }
        }
        let rise = r.w * 0.45;
        let quarter = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        self.b.tall = true;
        self.b.put(
            Shape::Gable,
            Surface::Pane,
            1.1,
            r.at(0.0, r.h + rise, 0.0),
            Vec3::new(r.w, rise, r.l),
            r.turn * quarter,
        );
        let n = (r.l * 2.0 / 1.2).round().max(1.0) as i32;
        for i in 0..=n {
            let x = -1.0 + 2.0 * i as f32 / n as f32;
            for z in [-1.0, 1.0] {
                let (a, c) = (r.at(x, r.h, z), r.at(x, r.h + rise * 2.0 + 0.01, 0.0));
                self.b.bar(Surface::Metal, 0.24, a, c, 0.025);
            }
        }
        self.b.tall = false;
    }

    /// What makes each village itself. Houses say where they belong with a word in their name.
    pub(super) fn villages(&mut self) {
        let mut bells: Vec<Vec3> = Vec::new();
        for bx in &self.spec.static_boxes {
            let part = Part::of(&bx.name);
            if bx.name.starts_with("fence_bell_post") {
                bells.push(bx.center + Vec3::Y * bx.half_extents.y);
            }
            if part == Some(Part::House) && bx.name.contains("bellfolk") {
                bells.push(bx.center + Vec3::Y * (bx.half_extents.y - 0.05));
            }
            if part == Some(Part::Road) && bx.name.contains("hush") {
                self.straw(bx);
            }
        }
        self.b.tall = true;
        for i in 0..bells.len() {
            let a = bells[i];
            let mut near: Vec<(f32, Vec3)> = bells[i + 1..]
                .iter()
                .map(|p| ((*p - a).length(), *p))
                .filter(|(d, _)| *d < 26.0)
                .collect();
            near.sort_by(|p, q| p.0.total_cmp(&q.0));
            for (d, p) in near.into_iter().take(2) {
                self.bell_line(a, p, d);
            }
        }
        self.b.tall = false;
    }

    /// Wire hung with bells and old tins, always above head height.
    fn bell_line(&mut self, a: Vec3, c: Vec3, d: f32) {
        let low = a.y.min(c.y);
        let lift = Vec3::Y * (3.4 - low).max(0.0);
        let (a, c) = (a + lift, c + lift);
        let sag = (d * 0.03).min(0.5);
        self.b.wire(a, c, sag, 0.010);
        let n = (d / 0.9) as i32;
        for i in 1..n {
            let k = i as f32 / n as f32;
            let p = a.lerp(c, k) - Vec3::Y * (sag * 4.0 * k * (1.0 - k) + 0.13);
            let bell = self.b.chance(0.5);
            let (rad, tall) = if bell { (0.065, 0.075) } else { (0.05, 0.08) };
            let tone = self.b.range(0.28, 0.5);
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                tone,
                p,
                Vec3::new(rad, tall, rad),
                Quat::IDENTITY,
            );
            if bell {
                let rim = Vec3::new(0.09, 0.018, 0.09);
                self.b.put(
                    Shape::Cylinder,
                    Surface::Metal,
                    tone,
                    p - Vec3::Y * 0.08,
                    rim,
                    Quat::IDENTITY,
                );
            }
        }
    }

    /// Straw on the road of the village that keeps silent.
    fn straw(&mut self, road: &StaticBoxSpec) {
        let h = road.half_extents;
        let top = road.center + Vec3::Y * (h.y + 0.006);
        for _ in 0..(h.x * h.z * 4.0 * 0.9) as i32 {
            let q = Vec3::new(self.b.range(-h.x, h.x), 0.0, self.b.range(-h.z, h.z));
            let rot = Quat::from_rotation_y(self.b.f() * 6.3);
            let half = Vec3::new(0.17, 0.004, 0.008);
            self.b
                .put(Shape::Cube, Surface::Cloth, 0.62, top + q, half, rot);
        }
    }

    /// Flat strips laid on a road: carpets of Hush, rails of the tram.
    pub(super) fn street_strip(&mut self, bx: &StaticBoxSpec) {
        if Part::of(&bx.name) == Some(Part::Tramway) {
            self.tram_line(bx);
            return;
        }
        // Carpets sewn end to end, each with a border and a middle stripe.
        let h = bx.half_extents;
        let n = (h.x.max(h.z) * 2.0 / 2.4).round().max(1.0) as i32;
        let r = Frame::new(bx, false);
        for i in 0..n {
            let x = -1.0 + (2 * i + 1) as f32 / n as f32;
            let hx = 1.0 / n as f32;
            let tone = self.b.range(0.14, 0.34);
            for (k, y, t) in [
                (0.97, 0.004, tone),
                (0.80, 0.008, tone * 1.9),
                (0.72, 0.012, tone),
            ] {
                self.slab(
                    &r,
                    Surface::Cloth,
                    t,
                    x,
                    (r.h, r.h + y),
                    0.0,
                    hx * k,
                    0.97 * k,
                );
            }
            self.slab(
                &r,
                Surface::Cloth,
                tone * 1.9,
                x,
                (r.h, r.h + 0.016),
                0.0,
                hx * 0.5,
                0.08,
            );
        }
    }

    /// The great gate: ribs, hazard edge, beacons on both sides.
    fn gateway(&mut self, bx: &StaticBoxSpec) {
        for f in faces(bx) {
            if !self.open(&f, 0.0) && !self.open(&f, f.half_len * 0.5) {
                continue;
            }
            let n = (f.half_len * 2.0 / 1.75).round().max(2.0) as i32;
            for i in 0..=n {
                let s = -f.half_len + 2.0 * f.half_len * i as f32 / n as f32;
                self.b.cube(
                    Surface::Metal,
                    0.26,
                    f.at(s, f.top * 0.5, 0.08),
                    f.half(0.11, f.top * 0.5, 0.09),
                );
            }
            for k in 1..5 {
                let y = f.top * k as f32 / 5.0;
                self.b.cube(
                    Surface::Girder,
                    0.30,
                    f.at(0.0, y, 0.14),
                    f.half(f.half_len, 0.14, 0.07),
                );
            }
            let half = Vec3::new(f.half_len, 0.35, 0.02);
            self.glyph(
                Surface::Sign,
                Glyph::Hazard,
                0.6,
                f.at(0.0, 0.55, 0.19),
                half,
                f.turn(),
            );
            self.sign(&f, 0.0, f.top * 0.5, 0.24, Glyph::Danger, 1.1, 1.0, 0.62);
            for s in [-1.0, 1.0] {
                self.beacon(f.at(s * (f.half_len + 0.3), f.top + 0.2, 0.3), 0.35);
            }
        }
    }

    /// Leg, beam or pipe of plain steel: flanges and hazard paint.
    fn steel_leg(&mut self, bx: &StaticBoxSpec) {
        let bottom = bx.center.y - bx.half_extents.y;
        if bottom > 3.0 {
            self.gantry(bx);
            return;
        }
        for f in sides(bx) {
            let mut y = 2.0;
            while y < f.top {
                self.b.cube(
                    Surface::Metal,
                    0.18,
                    f.at(0.0, y, 0.0),
                    f.half(f.half_len + 0.05, 0.06, 0.05),
                );
                y += 2.0;
            }
            let half = Vec3::new(f.half_len, 0.45, 0.010);
            self.glyph(
                Surface::Sign,
                Glyph::Hazard,
                0.6,
                f.at(0.0, 1.0, 0.012),
                half,
                f.turn(),
            );
        }
    }

    /// Tiled passage or station: pipes, cold tubes, shelter signs and counted nights.
    fn underpass(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let bottom = c.y - h.y;
        if bottom > 2.0 {
            let along_x = h.x >= h.z;
            let (len, wide) = if along_x { (h.x, h.z) } else { (h.z, h.x) };
            let rows: &[f32] = if wide > 6.0 { &[-0.5, 0.5] } else { &[0.0] };
            let n = (len * 2.0 / 7.0).round().max(1.0) as i32;
            for i in 0..n {
                let s = -len + (2 * i + 1) as f32 * len / n as f32;
                for d in rows {
                    let lit = self.b.chance(0.6);
                    let o = if along_x {
                        Vec3::new(s, 0.0, d * wide)
                    } else {
                        Vec3::new(d * wide, 0.0, s)
                    };
                    let half = |l: f32, y: f32, w: f32| {
                        if along_x {
                            Vec3::new(l, y, w)
                        } else {
                            Vec3::new(w, y, l)
                        }
                    };
                    let p = Vec3::new(c.x, bottom, c.z) + o;
                    self.b.cube(
                        Surface::Metal,
                        0.30,
                        p - Vec3::Y * 0.04,
                        half(0.9, 0.04, 0.12),
                    );
                    let (glass, tone) = if lit {
                        (Surface::Lamp, 0.5)
                    } else {
                        (Surface::Pane, 1.0)
                    };
                    self.b
                        .cube(glass, tone, p - Vec3::Y * 0.10, half(0.84, 0.02, 0.05));
                }
            }
            return;
        }
        for f in faces(bx) {
            let steps = (f.half_len * 2.0 / 5.5).round().max(1.0) as i32;
            for i in 0..steps {
                let s = -f.half_len + (2 * i + 1) as f32 * f.half_len / steps as f32;
                if !self.open(&f, s) {
                    continue;
                }
                let w = f.half_len / steps as f32;
                for (y, t) in [(f.top - 0.42, 0.06), (f.top - 0.60, 0.035)] {
                    self.b
                        .cube(Surface::Metal, 0.20, f.at(s, y, 0.09), f.half(w, t, t));
                }
                if !self.free(f.at(s, 0.0, 0.0), 0.3) {
                    continue;
                }
                match (self.b.f() * 5.0) as i32 {
                    0 => self.sign(&f, s, 1.9, 0.02, Glyph::Shelter, 0.36, 0.40, 0.66),
                    1 => self.arrow(&f, s, 1.8, 0.24, false),
                    2 => self.mark(&f, s, 1.4, Glyph::Tally, 0.8, 0.3, 0.2),
                    3 => self.mark(&f, s, 1.7, Glyph::Number, 0.42, 0.42, 0.15),
                    _ => self.mark(&f, s, 1.5, Glyph::Claws, 0.55, 0.8, 0.2),
                }
            }
        }
    }

    fn post(&mut self, bx: &StaticBoxSpec, r: &Frame) {
        if bx.name.contains("ladder") {
            for x in [-0.8, 0.8] {
                let (a, c) = (r.at(x, 0.0, 0.8), r.at(x, r.h, -0.8));
                self.b.bar(Surface::Timber, 0.34, a, c, 0.035);
            }
            let n = (r.h / 0.32) as i32;
            for i in 1..n {
                let k = i as f32 / n as f32;
                let z = 0.8 - 1.6 * k;
                let (a, c) = (r.at(-0.8, r.h * k, z), r.at(0.8, r.h * k, z));
                self.b.bar(Surface::Timber, 0.32, a, c, 0.02);
            }
        } else if bx.name.contains("board") {
            // Signs for people who do not speak outdoors: hands would need words, arrows do not.
            for x in [-0.85, 0.85] {
                self.b.bar(
                    Surface::Timber,
                    0.28,
                    r.at(x, 0.0, 0.0),
                    r.at(x, r.h, 0.0),
                    0.05,
                );
            }
            for f in faces(bx) {
                let y = r.h * 0.66;
                self.b.cube(
                    Surface::Timber,
                    0.34,
                    f.at(0.0, y, -f.thick * 0.4),
                    f.half(f.half_len, r.h * 0.30, 0.02),
                );
                for (s, g) in [
                    (-0.6, Glyph::Bus),
                    (0.0, Glyph::Danger),
                    (0.6, Glyph::Shelter),
                ] {
                    let half = r.h * 0.2;
                    self.sign(
                        &f,
                        s * f.half_len,
                        y,
                        -f.thick * 0.4 + 0.035,
                        g,
                        half,
                        half,
                        0.62,
                    );
                }
            }
        } else {
            self.b
                .bar(Surface::Timber, 0.26, r.foot, r.foot + Vec3::Y * r.h, 0.06);
            for k in [0.55, 0.75, 0.95] {
                let o = Vec3::new(
                    self.b.range(-0.09, 0.09),
                    r.h * k,
                    self.b.range(-0.09, 0.09),
                );
                let tin = Vec3::new(0.06, 0.08, 0.06);
                let tone = self.b.range(0.3, 0.5);
                self.b.put(
                    Shape::Cylinder,
                    Surface::Metal,
                    tone,
                    r.foot + o,
                    tin,
                    Quat::IDENTITY,
                );
            }
        }
    }

    fn bunk(&mut self, r: &Frame) {
        for x in [-0.95, 0.95] {
            for z in [-0.90, 0.90] {
                self.b.bar(
                    Surface::Metal,
                    0.20,
                    r.at(x, 0.0, z),
                    r.at(x, r.h, z),
                    0.025,
                );
            }
        }
        let decks: &[f32] = if r.h > 1.2 { &[0.24, 0.80] } else { &[0.82] };
        for k in decks {
            let y = r.h * k;
            self.slab(r, Surface::Metal, 0.20, 0.0, (y - 0.05, y), 0.0, 0.97, 0.95);
            let tone = self.b.range(0.3, 0.5);
            self.slab(r, Surface::Cloth, tone, 0.0, (y, y + 0.12), 0.0, 0.93, 0.88);
            self.slab(
                r,
                Surface::Cloth,
                0.62,
                0.76,
                (y + 0.10, y + 0.20),
                0.0,
                0.15,
                0.70,
            );
        }
    }

    /// Steel lid of a shelter with a wheel on it.
    fn hatch(&mut self, bx: &StaticBoxSpec) {
        let (c, h) = (bx.center, bx.half_extents);
        let top = c.y + h.y;
        self.b.cube(
            Surface::Metal,
            0.22,
            Vec3::new(c.x, top + 0.03, c.z),
            Vec3::new(h.x + 0.06, 0.04, h.z + 0.06),
        );
        let wheel = Vec3::new(0.30, 0.03, 0.30);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.40,
            Vec3::new(c.x, top + 0.14, c.z),
            wheel,
            Quat::IDENTITY,
        );
        for f in sides(bx) {
            self.sign(&f, 0.0, c.y, 0.015, Glyph::Shelter, 0.26, 0.28, 0.66);
        }
    }

    fn lattice(&mut self, r: &Frame, top: f32, taper: f32) {
        let foot = r.w.min(r.l);
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let at = |k: f32, x: f32, z: f32| {
            let half = foot * (1.0 - taper * k) * 0.94;
            r.foot + Vec3::new(x * half, top * k, z * half)
        };
        let n = (top / (foot * 1.6).max(1.2)).round().max(1.0) as i32;
        for i in 0..n {
            let (k0, k1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            for j in 0..4 {
                let ((x0, z0), (x1, z1)) = (corners[j], corners[(j + 1) % 4]);
                let t = 0.03 + foot * 0.022;
                self.b
                    .bar(Surface::Metal, 0.22, at(k0, x0, z0), at(k1, x0, z0), t);
                self.b.bar(
                    Surface::Metal,
                    0.20,
                    at(k1, x0, z0),
                    at(k1, x1, z1),
                    t * 0.7,
                );
                let (a, c) = if i % 2 == 0 {
                    (at(k0, x0, z0), at(k1, x1, z1))
                } else {
                    (at(k0, x1, z1), at(k1, x0, z0))
                };
                self.b.bar(Surface::Metal, 0.20, a, c, t * 0.6);
            }
        }
    }

    fn water_tower(&mut self, r: &Frame) {
        let tank = r.h * 0.30;
        self.lattice(r, r.h - tank, 0.1);
        self.b.tall = true;
        let rad = r.w.min(r.l);
        let half = Vec3::new(rad, tank * 0.5, rad);
        let c = r.foot + Vec3::Y * (r.h - tank * 0.5);
        self.b.put(
            Shape::Cylinder,
            Surface::Drum,
            0.30,
            c,
            half,
            Quat::IDENTITY,
        );
        let lid = Vec3::new(rad * 0.7, 0.2, rad * 0.7);
        let top = r.foot + Vec3::Y * (r.h + 0.2);
        self.b.put(
            Shape::Cylinder,
            Surface::Metal,
            0.26,
            top,
            lid,
            Quat::IDENTITY,
        );
        self.beacon(top + Vec3::Y * 0.2, 0.22);
        self.b.tall = false;
    }

    fn light_mast(&mut self, bx: &StaticBoxSpec, r: &Frame) {
        self.lattice(r, r.h, 0.2);
        self.b.tall = true;
        for f in sides(bx) {
            self.floodlight(&f, 0.0, f.top - 0.4, 1.3);
        }
        self.b.tall = false;
    }

    /// The biggest bell of the village that lives by noise.
    fn bell_tower(&mut self, r: &Frame) {
        self.lattice(r, r.h, 0.25);
        self.b.tall = true;
        let top = r.foot + Vec3::Y * r.h;
        let wide = r.w.min(r.l);
        let roof = Vec3::new(wide * 1.1, 0.5, wide * 1.1);
        self.b.put(
            Shape::Gable,
            Surface::Corrugated,
            0.26,
            top + Vec3::Y * 0.5,
            roof,
            Quat::IDENTITY,
        );
        for (y, rad, tall) in [(-0.7, 0.28, 0.22), (-1.1, 0.40, 0.24), (-1.38, 0.52, 0.06)] {
            let half = Vec3::new(rad, tall, rad);
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                0.42,
                top + Vec3::Y * y,
                half,
                Quat::IDENTITY,
            );
        }
        self.b.tall = false;
    }

    /// Rails in the street and the wire above them, for roads with "tram" in their name.
    fn tram_line(&mut self, road: &StaticBoxSpec) {
        let h = road.half_extents;
        let along_z = h.z >= h.x;
        let len = h.x.max(h.z);
        let quarter = if along_z {
            0.0
        } else {
            std::f32::consts::FRAC_PI_2
        };
        let turn = Quat::from_rotation_y(road.yaw + quarter);
        let (dir, side) = (turn * Vec3::Z, turn * Vec3::X);
        let top = Vec3::new(road.center.x, road.center.y + h.y, road.center.z);
        for d in [-0.76, 0.76] {
            for (o, w, tone) in [(0.0, 0.035, 0.55), (0.06, 0.02, 0.05)] {
                let half = Vec3::new(w, 0.004, len);
                let c = top + side * (d + o) + Vec3::Y * 0.006;
                self.b.put(Shape::Cube, Surface::Metal, tone, c, half, turn);
            }
        }
        self.b.tall = true;
        let wire = top + Vec3::Y * 5.7;
        let n = (len * 2.0 / 14.0).round().max(1.0) as i32;
        for i in 0..n {
            let at = |k: i32| wire + dir * (-len + 2.0 * len * k as f32 / n as f32);
            self.b.bar(Surface::Metal, 0.10, at(i), at(i + 1), 0.014);
            let m = (at(i) + at(i + 1)) * 0.5 + Vec3::Y * 0.12;
            let reach = h.x.min(h.z) + 2.5;
            self.b.bar(
                Surface::Metal,
                0.10,
                m - side * reach + Vec3::Y * 0.5,
                m,
                0.010,
            );
            self.b.bar(
                Surface::Metal,
                0.10,
                m,
                m + side * reach + Vec3::Y * 0.5,
                0.010,
            );
        }
        self.b.tall = false;
    }
}
