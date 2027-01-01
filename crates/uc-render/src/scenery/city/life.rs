//! Signs that people live here: washing between houses, bicycles, papers, wood for the winter.
//! All of it hangs above heads or leans flat on a wall.

use super::*;

impl City<'_> {
    pub(super) fn life(&mut self) {
        self.washing();
        let spec = self.spec;
        for bx in &spec.static_boxes {
            match Part::of(&bx.name).filter(|_| bx.collidable) {
                Some(Part::Block | Part::Shop | Part::Office)
                    if bx.center.y - bx.half_extents.y < 0.3 =>
                {
                    for f in sides(bx) {
                        if self.b.chance(0.45) {
                            let s = self.b.range(-0.8, 0.8) * (f.half_len - 1.0).max(0.0);
                            if self.wall_spot(&f, s, 1.0) {
                                self.bicycle(&f, s);
                            }
                        }
                    }
                }
                Some(Part::Kiosk) => self.newsstand(bx),
                Some(Part::House) => self.homestead(bx),
                Some(Part::Tanktrap) if bx.name.contains("flower") => self.blossom(bx),
                _ => {}
            }
        }
    }

    /// Room for something `half` wide against this wall.
    fn wall_spot(&self, f: &Face, s: f32, half: f32) -> bool {
        s.abs() + half < f.half_len
            && [-1.0, 0.0, 1.0].iter().all(|k| self.open(f, s + k * half))
            && self.free(f.at(s, 0.0, 0.0), half + 0.4)
    }

    fn bicycle(&mut self, f: &Face, s: f32) {
        let lying = Quat::from_rotation_arc(Vec3::Y, f.out);
        let hub = [-0.50, 0.50].map(|x| f.at(s + x, 0.33, 0.16));
        for c in hub {
            for (r, t, tone, kind) in [
                (0.33, 0.016, 0.07, Surface::Cloth),
                (0.285, 0.020, 0.42, Surface::Metal),
                (0.05, 0.030, 0.20, Surface::Metal),
            ] {
                let half = Vec3::new(r, t, r);
                self.b.put(Shape::Cylinder, kind, tone, c, half, lying);
            }
        }
        let tone = self.b.range(0.20, 0.60);
        let p = |x: f32, y: f32| f.at(s + x, y, 0.16);
        let (crank, seat, head) = (p(-0.06, 0.30), p(-0.20, 0.78), p(0.36, 0.80));
        for (a, b, t) in [
            (hub[0], crank, 0.014),
            (hub[0], seat, 0.012),
            (crank, seat, 0.018),
            (crank, head, 0.020),
            (seat, head, 0.018),
            (hub[1], p(0.34, 0.98), 0.015),
        ] {
            self.b.bar(Surface::CarPaint, tone, a, b, t);
        }
        self.b.cube(
            Surface::Cloth,
            0.08,
            p(-0.22, 0.84),
            f.half(0.13, 0.025, 0.06),
        );
        self.b.cube(
            Surface::Metal,
            0.18,
            p(0.33, 0.99),
            f.half(0.05, 0.014, 0.13),
        );
        if self.b.chance(0.5) {
            self.b.cube(
                Surface::Sandbag,
                0.40,
                p(0.55, 0.86),
                f.half(0.15, 0.11, 0.11),
            );
        }
    }

    fn newsstand(&mut self, bx: &StaticBoxSpec) {
        for f in sides(bx) {
            if f.half_len < 1.0 || !self.open(&f, 0.0) || self.b.chance(0.35) {
                continue;
            }
            // Papers under the hatch, pegged in rows.
            let n = (f.half_len * 2.0 / 0.26) as i32;
            for i in 0..n {
                let s = -f.half_len + 0.16 + i as f32 * 0.26;
                let lean = f.turn() * Quat::from_rotation_z(self.b.range(-0.05, 0.05));
                let g = if self.b.chance(0.25) {
                    Glyph::Picture
                } else {
                    Glyph::Squiggles
                };
                let half = Vec3::new(0.105, 0.15, 0.005);
                self.glyph(Surface::Sign, g, 0.70, f.at(s, 0.78, 0.035), half, lean);
                if matches!(g, Glyph::Squiggles) {
                    self.b.pieces.last_mut().expect("just added").ember = -1.0;
                }
            }
        }
    }

    /// Flowers planted in a tank trap, thick and cared for.
    fn blossom(&mut self, bx: &StaticBoxSpec) {
        let h = bx.half_extents;
        let foot = bx.center - Vec3::Y * h.y;
        let r = h.x.min(h.z);
        for i in 0..5 {
            let a = i as f32 * 1.2566;
            let p = foot + Vec3::new(a.cos(), 0.0, a.sin()) * r * 0.62;
            self.b.put(
                Shape::Cylinder,
                Surface::Metal,
                0.32,
                p + Vec3::Y * 0.13,
                Vec3::new(0.15, 0.13, 0.15),
                Quat::IDENTITY,
            );
            for k in 0..7 {
                let b = k as f32 * 2.4;
                let q = p + Vec3::new(b.cos() * 0.10, self.b.range(0.30, 0.52), b.sin() * 0.10);
                self.b
                    .bar(Surface::Cloth, 0.28, p + Vec3::Y * 0.24, q, 0.010);
                let rot = tumble(b, 0.6, 0.2);
                let half = Vec3::new(0.045, 0.014, 0.045);
                self.b.put(Shape::Cube, Surface::Plain, 0.88, q, half, rot);
            }
        }
    }

    /// Winter wood, tools, a ladder and washing around a village house.
    fn homestead(&mut self, bx: &StaticBoxSpec) {
        for (i, f) in sides(bx).into_iter().enumerate() {
            let s = self.b.range(-0.45, 0.45) * f.half_len;
            if !self.wall_spot(&f, s, 0.9) {
                continue;
            }
            match i {
                0 | 2 => {
                    // Split logs, round ends out.
                    let lying = Quat::from_rotation_arc(Vec3::Y, f.out);
                    for row in 0..5 {
                        for k in 0..9 - row % 2 {
                            let x = s - 0.72 + k as f32 * 0.18 + (row % 2) as f32 * 0.09;
                            let r = self.b.range(0.074, 0.090);
                            let tone = self.b.range(0.28, 0.55);
                            self.b.put(
                                Shape::Cylinder,
                                Surface::Timber,
                                tone,
                                f.at(x, 0.09 + row as f32 * 0.155, 0.17),
                                Vec3::new(r, 0.17, r),
                                lying,
                            );
                        }
                    }
                }
                1 => {
                    let (a, b) = (s - 0.2, s + 0.2);
                    for x in [a, b] {
                        let (p, q) = (f.at(x, 0.0, 0.22), f.at(x, f.top + 0.4, 0.05));
                        self.b.bar(Surface::Timber, 0.38, p, q, 0.022);
                    }
                    let n = (f.top / 0.32) as i32;
                    for k in 1..=n {
                        let y = k as f32 * 0.32;
                        let d = 0.22 - 0.17 * y / (f.top + 0.4);
                        self.b
                            .bar(Surface::Timber, 0.34, f.at(a, y, d), f.at(b, y, d), 0.014);
                    }
                }
                _ => {
                    for k in 0..4 {
                        let x = s - 0.45 + k as f32 * 0.3;
                        let (p, q) = (f.at(x, 0.05, 0.10), f.at(x, 1.5, 0.05));
                        self.b.bar(Surface::Timber, 0.36, p, q, 0.014);
                        let half = f.half(0.09, 0.05 + 0.03 * k as f32, 0.012);
                        self.b.cube(Surface::Metal, 0.30, q, half);
                    }
                }
            }
        }
        // Washing from the eaves to a pole.
        let f = sides(bx)[1];
        let a = f.at(-f.half_len * 0.5, f.top.min(3.0), 0.1);
        let b = f.at(-f.half_len * 0.5, 2.75, 6.5);
        if self.reach.at(b.x, b.z) && self.free(Vec3::new(b.x, 0.0, b.z), 0.6) {
            let foot = Vec3::new(b.x, 0.0, b.z);
            self.b
                .bar(Surface::Timber, 0.26, foot, b + Vec3::Y * 0.1, 0.045);
            self.line_of_washing(a, b);
        }
    }

    /// Wire with clothes on it, all of it over the heads.
    pub(super) fn line_of_washing(&mut self, a: Vec3, b: Vec3) {
        let sag = 0.12;
        self.b.wire(a, b, sag, 0.008);
        let d = b - a;
        let len = d.length();
        let rot = Quat::from_rotation_y((-d.z).atan2(d.x));
        let mut s = 0.5;
        while s < len - 0.6 {
            let w = self.b.range(0.16, 0.42);
            let drop = self.b.range(0.18, 0.38);
            let k = (s + w) / len;
            let p = a.lerp(b, k) - Vec3::Y * (sag * 4.0 * k * (1.0 - k) + drop);
            let tone = if self.b.chance(0.55) {
                self.b.range(0.55, 0.85)
            } else {
                self.b.range(0.15, 0.40)
            };
            let half = Vec3::new(w, drop, 0.010);
            self.b
                .put(Shape::Cube, Surface::Hanging, tone, p, half, rot);
            s += w * 2.0 + self.b.range(0.08, 0.35);
        }
    }

    /// Lines across the lanes, from house to house.
    fn washing(&mut self) {
        let spec = self.spec;
        let homes: Vec<&StaticBoxSpec> = spec
            .static_boxes
            .iter()
            .filter(|x| {
                matches!(Part::of(&x.name), Some(Part::Block | Part::Shop))
                    && x.center.y + x.half_extents.y > 6.0
                    && x.center.y - x.half_extents.y < 0.5
            })
            .collect();
        self.b.tall = true;
        for (i, p) in homes.iter().enumerate() {
            for q in &homes[i + 1..] {
                let d = q.center - p.center;
                let room = d.abs() - p.half_extents - q.half_extents;
                // Facing each other over a gap a neighbour could shout across.
                let along_x = room.x > 0.0;
                let (gap, side) = if along_x {
                    (room.x, room.z)
                } else {
                    (room.z, room.x)
                };
                if !(3.0..11.0).contains(&gap) || side > -2.0 || !self.b.chance(0.6) {
                    continue;
                }
                let y = self.b.range(5.3, 5.9);
                let mid = |a: f32, ah: f32, b: f32, bh: f32| {
                    ((a - ah).max(b - bh) + (a + ah).min(b + bh)) * 0.5
                };
                let (pc, ph, qc, qh) = (p.center, p.half_extents, q.center, q.half_extents);
                let (a, b) = if along_x {
                    let z = mid(pc.z, ph.z, qc.z, qh.z) + self.b.range(-0.6, 0.6);
                    let k = d.x.signum();
                    (
                        Vec3::new(pc.x + ph.x * k, y, z),
                        Vec3::new(qc.x - qh.x * k, y, z),
                    )
                } else {
                    let x = mid(pc.x, ph.x, qc.x, qh.x) + self.b.range(-0.6, 0.6);
                    let k = d.z.signum();
                    (
                        Vec3::new(x, y, pc.z + ph.z * k),
                        Vec3::new(x, y, qc.z - qh.z * k),
                    )
                };
                self.line_of_washing(a, b);
            }
        }
        self.b.tall = false;
    }
}
