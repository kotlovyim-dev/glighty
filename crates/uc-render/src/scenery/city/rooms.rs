//! Rooms seen from one to six metres away. A `room_ceiling_*` box makes a room, its name says
//! what sort (see [`Look`]); furniture boxes are drawn as what they are, walls get the things
//! of whoever lives or works there. Pieces with a phase belong to the ordinary day (1) or to
//! the time after the attack (2); the renderer swaps them while nobody is looking.

use super::props::Frame;
use super::*;

/// Who lives in a flat, see [`Room::owner`].
fn owner_of(tag: &str) -> u8 {
    let has = |words: &[&str]| words.iter().any(|w| tag.contains(w));
    if has(&["three", "pupil", "boy", "child", "student"]) {
        1
    } else if has(&["four", "maker", "driver", "workshop"]) {
        2
    } else if has(&["old", "grand", "elder"]) {
        3
    } else if has(&["sew", "seam", "tailor"]) {
        4
    } else if has(&["flat", "bedroom"]) {
        0
    } else {
        (tag.bytes().map(u32::from).sum::<u32>() % 5) as u8
    }
}

/// All rooms of the level, the cafe among them: every `room_floor_*` with a ceiling over it.
/// A ceiling without such a floor is a room as well, a flight of stairs for example.
/// Some of the piece is in the room, like a drain pipe that runs down past two storeys.
pub(super) fn hangs_in(p: &Piece, r: &Room) -> bool {
    let m = &p.model;
    let c = m.w_axis;
    let tall = m.x_axis.y.abs() + m.y_axis.y.abs() + m.z_axis.y.abs();
    let edge = 0.005;
    c.x > r.lo.x + edge
        && c.x < r.hi.x - edge
        && c.z > r.lo.z + edge
        && c.z < r.hi.z - edge
        && c.y + tall > r.lo.y + 0.2
        && c.y - tall < r.hi.y - 0.1
}

pub(super) fn rooms(spec: &WorldSpec) -> Vec<Room> {
    let all = || spec.static_boxes.iter().map(|x| (x, Part::of(&x.name)));
    let over = |x: &StaticBoxSpec, p: Vec3, extra: f32| {
        let d = (p - x.center).abs() - x.half_extents;
        d.x < extra && d.z < extra
    };
    let tag_of = |name: &str, word: &str| {
        if name.starts_with("cafe") {
            return "cafe".to_owned();
        }
        if name.starts_with("tram") {
            return "tram".to_owned();
        }
        let tail = name.rsplit(word).next().unwrap_or("").trim_matches('_');
        // Pieces of one floor: `flat_0`, `flat_1`.
        tail.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_')
            .to_owned()
    };
    let ceilings: Vec<&StaticBoxSpec> = all()
        .filter(|(_, p)| matches!(p, Some(Part::RoomCeiling | Part::CafeCeiling)))
        .map(|(x, _)| x)
        .collect();
    let mut used = vec![false; ceilings.len()];
    let mut out: Vec<(String, Room)> = Vec::new();
    let mut add = |tag: String, lo: Vec3, hi: Vec3| {
        let same = |(t, r): &&mut (String, Room)| *t == tag && (r.lo.y - lo.y).abs() < 0.5;
        if let Some((_, r)) = out.iter_mut().find(same) {
            r.lo = r.lo.min(lo);
            r.hi = r.hi.max(hi);
            return;
        }
        let (look, owner) = (Look::of(&tag), owner_of(&tag));
        let windows = None;
        let room = Room {
            lo,
            hi,
            windows,
            look,
            owner,
        };
        out.push((tag, room));
    };
    for (x, part) in all() {
        if !matches!(part, Some(Part::RoomFloor | Part::CafeFloor)) {
            continue;
        }
        let top = x.center.y + x.half_extents.y;
        let roof = ceilings
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                let y = c.center.y - c.half_extents.y;
                over(c, x.center, 0.0) && y > top + 1.8 && y < top + 7.0
            })
            .min_by(|a, b| a.1.center.y.total_cmp(&b.1.center.y));
        let Some((i, c)) = roof else {
            continue;
        };
        used[i] = true;
        let (mut lo, mut hi) = (x.center - x.half_extents, x.center + x.half_extents);
        lo.y = top - 0.12;
        hi.y = c.center.y - c.half_extents.y + 0.02;
        add(tag_of(&x.name, "floor"), lo, hi);
    }
    for (c, _) in ceilings.iter().zip(&used).filter(|(_, used)| !**used) {
        let (mut lo, mut hi) = (c.center - c.half_extents, c.center + c.half_extents);
        hi.y = lo.y + 0.02;
        let steps = all()
            .filter(|(x, p)| *p == Some(Part::Stairs) && over(c, x.center, 0.3))
            .map(|(x, _)| x.center.y - x.half_extents.y)
            .fold(f32::MAX, f32::min);
        lo.y = if steps < hi.y {
            steps - 0.12
        } else {
            (hi.y - 3.6).max(-0.12)
        };
        add(tag_of(&c.name, "ceiling"), lo, hi);
    }
    let mut rooms: Vec<Room> = out.into_iter().map(|(_, r)| r).collect();
    for r in &mut rooms {
        let (mut sum, mut n) = (Vec3::ZERO, 0.0f32);
        for (x, part) in all() {
            let near = Vec3::new(0.5, 0.0, 0.5);
            let c = x.center;
            if matches!(part, Some(Part::CafeWindow | Part::RoomWindow))
                && c.cmpgt(r.lo - near).all()
                && c.cmplt(r.hi + near).all()
            {
                sum += c;
                n += 1.0;
            }
        }
        r.windows = (n > 0.0).then(|| sum / n.max(1.0));
    }
    rooms
}

const WHITE: f32 = 0.78;

impl City<'_> {
    pub(super) fn room_at(&self, p: Vec3) -> Option<usize> {
        self.rooms.iter().position(|r| r.holds(p))
    }

    /// Floor one could stand on. Upstairs that is wherever no furniture is.
    fn stand(&self, p: Vec3) -> bool {
        if p.y < 1.0 {
            return self.reach.at(p.x, p.z);
        }
        self.room_at(p + Vec3::Y).is_some()
            && !self.spec.static_boxes.iter().any(|x| {
                let d = (p + Vec3::Y * 0.6 - x.center).abs() - x.half_extents;
                x.collidable && d.x < 0.15 && d.z < 0.15 && d.y < 0.5
            })
    }

    /// Box frame whose +z side is the one people stand at.
    fn facing(&self, bx: &StaticBoxSpec) -> Frame {
        let r = Frame::new(bx, false);
        let side = |k: f32| {
            let p = r.foot + r.turn * Vec3::new(0.0, 0.0, k * (r.w + 0.45));
            self.stand(p)
        };
        let flip = match (side(1.0), side(-1.0)) {
            (true, false) => false,
            (false, true) => true,
            _ => self.room_at(bx.center).is_some_and(|i| {
                let mid = (self.rooms[i].lo + self.rooms[i].hi) * 0.5;
                (r.turn.inverse() * (mid - r.foot)).z < 0.0
            }),
        };
        Frame::new(bx, flip)
    }

    fn spot(r: &Frame, at: [f32; 3]) -> Vec3 {
        r.foot + r.turn * Vec3::from(at)
    }

    /// Box in metres: x along the long side from its middle, y up, z towards the front.
    fn bit(&mut self, r: &Frame, s: Surface, tone: f32, at: [f32; 3], half: [f32; 3]) {
        let c = Self::spot(r, at);
        self.b
            .put(Shape::Cube, s, tone, c, Vec3::from(half), r.turn);
    }

    /// Upright cylinder: radius and half height.
    fn can(&mut self, r: &Frame, s: Surface, tone: f32, at: [f32; 3], rad: f32, hy: f32) {
        self.round(s, tone, Self::spot(r, at), rad, hy);
    }

    fn round(&mut self, s: Surface, tone: f32, c: Vec3, rad: f32, hy: f32) {
        let half = Vec3::new(rad, hy, rad);
        self.b
            .put(Shape::Cylinder, s, tone, c, half, Quat::IDENTITY);
    }

    /// Disc lying against the front.
    fn dial(&mut self, r: &Frame, s: Surface, tone: f32, at: [f32; 3], rad: f32, thick: f32) {
        let rot = r.turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let half = Vec3::new(rad, thick, rad);
        self.b
            .put(Shape::Cylinder, s, tone, Self::spot(r, at), half, rot);
    }

    fn tube(&mut self, s: Surface, tone: f32, a: Vec3, b: Vec3, r: f32) {
        let d = b - a;
        let rot = Quat::from_rotation_arc(Vec3::Y, d.normalize_or(Vec3::Y));
        let half = Vec3::new(r, d.length() * 0.5, r);
        self.b
            .put(Shape::Cylinder, s, tone, (a + b) * 0.5, half, rot);
    }

    pub(super) fn emit(&mut self, kind: Emit, pos: Vec3, phase: u8) {
        self.emitters.push(Emitter {
            kind,
            pos,
            zone: self.b.zone,
            phase,
        });
    }

    pub(super) fn furnish(&mut self) {
        let spec = self.spec;
        for bx in &spec.static_boxes {
            let Some(part) = Part::of(&bx.name) else {
                continue;
            };
            let zone = self.room_at(bx.center);
            let look = zone.map(|i| self.rooms[i].look);
            self.b.zone = zone.map_or(0, |i| i as u8 + 1);
            if self.named_piece(bx, look) {
                continue;
            }
            match part {
                Part::Shelf => self.shelf(bx, look),
                Part::Bed => self.bed(bx),
                Part::Sofa => self.sofa(bx),
                Part::Fridge => self.fridge(bx),
                Part::Stove => self.stove(bx),
                Part::Sink => self.sink(bx),
                Part::Washer => self.washer(bx),
                Part::Locker => self.locker(bx),
                Part::Bin => self.bin(bx),
                Part::Van => {
                    let r = self.facing(bx);
                    self.van(&r);
                }
                Part::Cordon => self.cordon(bx),
                Part::Grille => self.grille(bx),
                Part::Door => self.door_frame(bx, false),
                Part::Stairs => self.stairs(bx),
                Part::TramSeat => self.tram_seat(bx),
                Part::TramPole => {
                    self.round(Surface::Metal, 0.62, bx.center, 0.022, bx.half_extents.y);
                }
                Part::TramWall => self.tram_wall(bx),
                Part::RoomWindow => {
                    if look == Some(Look::Tram) || bx.name.starts_with("tram") {
                        self.tram_window(bx);
                    } else {
                        self.window_frame(bx);
                        self.window_dress(bx, look);
                    }
                }
                // Those of the cafe are set by `cafe`.
                Part::CafeTable if zone.is_some() && look != Some(Look::Cafe) => {
                    let owner = self.rooms[zone.unwrap_or(0)].owner;
                    if bx.half_extents.x.min(bx.half_extents.z) < 0.25 {
                        // Dishes: `dinner` and `table` bring their own.
                    } else if look == Some(Look::Flat) && owner == 0 {
                        self.dinner(bx);
                    } else if look == Some(Look::Flat) {
                        self.workbench(bx, owner);
                    } else {
                        self.table(bx, true);
                    }
                }
                Part::CafeCounter if zone.is_some() && look != Some(Look::Cafe) => {
                    self.worktop(bx);
                }
                Part::CafeWindow if zone.is_some() && look != Some(Look::Cafe) => {
                    self.window_frame(bx);
                    self.window_dress(bx, look);
                }
                Part::CafeChair if zone.is_some() && look != Some(Look::Cafe) => {
                    let near = spec
                        .static_boxes
                        .iter()
                        .filter(|t| Part::of(&t.name) == Some(Part::CafeTable))
                        .map(|t| t.center - bx.center)
                        .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
                        .unwrap_or(Vec3::Z);
                    self.chair(bx, near, false);
                }
                _ => {}
            }
        }
        for i in 0..self.rooms.len() {
            self.b.zone = i as u8 + 1;
            self.dress_room(i);
        }
        for door in &spec.doors {
            let (center, half_extents) = door.closed_box();
            let mut bx = spec.static_boxes[0].clone();
            bx.name = door.name.clone();
            bx.center = center;
            bx.half_extents = half_extents;
            self.b.zone = self.room_at(center).map_or(0, |i| i as u8 + 1);
            self.door_frame(&bx, true);
        }
        self.b.zone = 0;
        self.outer_walls();
    }

    /// What hangs and stands along the walls of a room, its lamps, and what the attack left.
    fn dress_room(&mut self, i: usize) {
        let spec = self.spec;
        let room = self.rooms[i].clone();
        let look = room.look;
        let floor = room.lo.y + 0.12;
        let set: &[u8] = match look {
            Look::Cafe => &[0, 1, 2, 3, 4, 5, 6, 7],
            Look::Kitchen => &[8, 9, 18, 1, 22, 21],
            Look::Store => &[9, 19, 15, 21, 16],
            Look::Stair => &[11, 7, 1, 10, 21, 20],
            Look::Flat => match room.owner {
                0 => &[17, 14, 13, 5, 20, 2, 6],
                1 => &[23, 25, 13, 22, 23, 2],
                2 => &[24, 25, 22, 16, 24, 9],
                3 => &[17, 26, 27, 9, 17, 5],
                _ => &[28, 14, 18, 27, 28],
            },
            Look::Passage => &[16, 10, 15, 21, 1, 10],
            Look::Laundry => &[12, 18, 7, 15, 10],
            Look::Tent => &[2, 1, 7],
            Look::Tram => &[],
        };
        let shell = |x: &StaticBoxSpec| {
            matches!(
                Part::of(&x.name),
                Some(
                    Part::RoomWall
                        | Part::CafeWall
                        | Part::RoomFloor
                        | Part::CafeFloor
                        | Part::RoomCeiling
                        | Part::CafeCeiling
                        | Part::CafeTerrace
                        | Part::Pavement
                        | Part::Road
                        | Part::Yard
                )
            )
        };
        let mid = (room.lo + room.hi) * 0.5;
        let size = room.hi - room.lo;
        let solid: Vec<&StaticBoxSpec> = spec
            .static_boxes
            .iter()
            .filter(|x| {
                // Houses next door and above are not in the way of a picture.
                let d = (x.center - mid).abs() - x.half_extents - size * 0.5;
                let within = x.half_extents.max_element() < 4.0
                    && !x.name.starts_with("block_")
                    && !x.name.starts_with("office_");
                !shell(x)
                    && within
                    && d.x < 0.2
                    && d.z < 0.2
                    && x.center.y - x.half_extents.y < room.hi.y
                    && x.center.y + x.half_extents.y > floor + 0.2
            })
            .collect();
        let mut slot = 0;
        for bx in &spec.static_boxes {
            if !matches!(Part::of(&bx.name), Some(Part::RoomWall | Part::CafeWall)) {
                continue;
            }
            for f in sides(bx) {
                let foot = bx.center.y - bx.half_extents.y;
                if (foot - floor).abs() > 0.4 || f.top < floor + 2.1 {
                    continue;
                }
                // The part of this wall that belongs to the room.
                let ends = [room.lo, room.hi].map(|p| (p - f.base).dot(f.along));
                let from = ends[0].min(ends[1]).max(-f.half_len);
                let to = ends[0].max(ends[1]).min(f.half_len);
                let f = Face {
                    base: f.base + Vec3::Y * floor + f.along * (from + to) * 0.5,
                    half_len: (to - from) * 0.5,
                    top: f.top.min(room.hi.y) - floor,
                    ..f
                };
                if f.half_len < 0.5 || !room.holds(f.at(0.0, 1.0, 0.2)) {
                    continue;
                }
                if matches!(look, Look::Flat | Look::Stair | Look::Kitchen) {
                    // Skirting board.
                    self.b.cube(
                        Surface::Timber,
                        0.24,
                        f.at(0.0, 0.055, 0.012),
                        f.half(f.half_len, 0.055, 0.012),
                    );
                }
                let n = (f.half_len * 2.0 / 1.55).floor() as i32;
                for k in 0..n {
                    let s = -f.half_len + (k as f32 + 0.5) * f.half_len * 2.0 / n as f32;
                    let p = f.at(s, 1.4, 0.0);
                    let taken = solid.iter().any(|c| {
                        let door = matches!(Part::of(&c.name), Some(Part::Door | Part::CafeDoor));
                        let d = (c.center - p).abs() - c.half_extents;
                        d.x.max(d.z) < if door { 0.95 } else { 0.62 }
                    });
                    let by_door = spec.doors.iter().any(|x| {
                        let (c, h) = x.closed_box();
                        let d = (c - p).abs() - h;
                        d.x.max(d.z) < 0.85 && (c.y - floor - 1.0).abs() < 1.0
                    });
                    if taken || by_door || !room.holds(f.at(s, 1.4, 0.3)) || set.is_empty() {
                        continue;
                    }
                    self.wall_piece(&f, s, set[slot % set.len()]);
                    slot += 1;
                    // The safe room stays whole.
                    if look != Look::Flat && self.b.chance(0.35) {
                        self.b.phase = 2;
                        let y = self.b.range(1.0, 1.7);
                        self.mark(&f, s + 0.3, y, Glyph::Claws, 0.55, 0.62, 0.2);
                        self.b.phase = 0;
                    }
                }
            }
        }
        for light in &spec.lights {
            let burns = ["rift", "fire", "ember", "stove"]
                .iter()
                .any(|w| light.name.contains(w));
            if !burns && room.holds(light.position) && look != Look::Cafe {
                self.room_lamp(light.position, &room);
            }
        }
        if look == Look::Flat {
            // Rug with a border and fringes, a little askew.
            let half = Vec3::new((size.x * 0.24).min(1.25), 0.006, (size.z * 0.24).min(0.95));
            let turn = Quat::from_rotation_y(self.b.range(-0.08, 0.08));
            let at = Vec3::new(mid.x, floor + 0.006, mid.z);
            let long = half.x >= half.z;
            for (k, tone, y) in [(1.0, 0.22, 0.0), (0.88, 0.52, 0.002), (0.80, 0.28, 0.004)] {
                let edge = half * Vec3::new(k, 1.0, k);
                self.b.put(
                    Shape::Cube,
                    Surface::Cloth,
                    tone,
                    at + Vec3::Y * y,
                    edge,
                    turn,
                );
            }
            for i in -2..=2 {
                let step = if long {
                    Vec3::X * half.x
                } else {
                    Vec3::Z * half.z
                } * 0.3;
                let c = at + turn * (step * i as f32) + Vec3::Y * 0.006;
                let rot = turn * Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
                let d = Vec3::new(0.10, 0.006, 0.10);
                self.b.put(Shape::Cube, Surface::Cloth, 0.56, c, d, rot);
            }
            for i in 0..24 {
                let s = (i as f32 + 0.5) / 12.0 - 1.0;
                let (s, side) = if i % 2 == 0 { (s, 1.0) } else { (s, -1.0) };
                let o = if long {
                    Vec3::new(side * (half.x + 0.03), 0.0, s * half.z)
                } else {
                    Vec3::new(s * half.x, 0.0, side * (half.z + 0.03))
                };
                let d = if long {
                    Vec3::new(0.035, 0.003, 0.006)
                } else {
                    Vec3::new(0.006, 0.003, 0.035)
                };
                self.b
                    .put(Shape::Cube, Surface::Cloth, 0.66, at + turn * o, d, turn);
            }
        }
        match look {
            Look::Passage | Look::Store => self.ceiling_pipes(&room),
            Look::Laundry => {
                for k in [0.32, 0.62] {
                    let (a, b) = Self::lengthwise(&room, k, room.hi.y - 0.25);
                    self.line_of_washing(a, b);
                }
            }
            _ => {}
        }
        if look != Look::Flat {
            self.wreckage(&room, floor);
        }
    }

    /// Line along the long side of a room, `k` of the way across it.
    fn lengthwise(room: &Room, k: f32, y: f32) -> (Vec3, Vec3) {
        let (lo, hi) = (room.lo, room.hi);
        if hi.x - lo.x > hi.z - lo.z {
            let z = lo.z + (hi.z - lo.z) * k;
            (Vec3::new(lo.x + 0.2, y, z), Vec3::new(hi.x - 0.2, y, z))
        } else {
            let x = lo.x + (hi.x - lo.x) * k;
            (Vec3::new(x, y, lo.z + 0.2), Vec3::new(x, y, hi.z - 0.2))
        }
    }

    /// Lamp of a room, hanging where the level has its light.
    fn room_lamp(&mut self, p: Vec3, room: &Room) {
        let top = room.hi.y;
        if matches!(
            room.look,
            Look::Passage | Look::Store | Look::Tram | Look::Stair
        ) {
            // Glass dome in a wire cage, screwed to the ceiling.
            let c = Vec3::new(p.x, top - 0.05, p.z);
            self.round(Surface::Metal, 0.16, c, 0.14, 0.03);
            self.round(Surface::Lamp, 0.62, c - Vec3::Y * 0.07, 0.095, 0.05);
            for k in 0..4 {
                let a = k as f32 * std::f32::consts::FRAC_PI_2;
                let o = c + Vec3::new(a.cos(), 0.0, a.sin()) * 0.115;
                self.b
                    .bar(Surface::Metal, 0.14, o, o - Vec3::Y * 0.14, 0.005);
            }
            self.emit(Emit::Glow, c - Vec3::Y * 0.12, 0);
            return;
        }
        let y = p.y.min(top - 0.35).max(room.lo.y + 2.05);
        let at = Vec3::new(p.x, y, p.z);
        self.pendant(at, top);
        self.emit(Emit::Moths, at - Vec3::Y * 0.05, 0);
    }

    /// Tin shade on a cord. It swings: a little on a quiet day, more after the attack.
    pub(super) fn pendant(&mut self, at: Vec3, top: f32) {
        let cord = (top - at.y) * 0.5;
        for (s, tone, dy, r, hy) in [
            (Surface::Swing, 0.08, cord, 0.006, cord),
            (Surface::Swing, 0.20, 0.0, 0.21, 0.025),
            (Surface::Swing, 0.20, 0.045, 0.15, 0.025),
            (Surface::Swing, 0.20, 0.09, 0.08, 0.03),
            (Surface::SwingLamp, 0.70, -0.035, 0.055, 0.04),
        ] {
            self.round(s, tone, at + Vec3::Y * dy, r, hy);
            // The shader needs the height of the hook.
            self.b.pieces.last_mut().expect("just added").ember = -top;
        }
        self.emit(Emit::Glow, at - Vec3::Y * 0.06, 0);
    }

    fn ceiling_pipes(&mut self, room: &Room) {
        let wide = (room.hi.x - room.lo.x).min(room.hi.z - room.lo.z).max(0.5);
        for (d, r) in [(0.34, 0.055), (0.48, 0.035), (0.58, 0.022)] {
            let (a, b) = Self::lengthwise(room, d / wide, room.hi.y - 0.16);
            self.tube(Surface::Metal, 0.30, a, b, r);
            let n = ((b - a).length() / 1.8) as i32;
            for i in 0..n {
                let p = a.lerp(b, (i as f32 + 0.5) / n as f32);
                self.b.cube(Surface::Metal, 0.15, p, Vec3::splat(r + 0.012));
            }
            if r > 0.05 {
                self.emit(Emit::Drip, a.lerp(b, 0.37) - Vec3::Y * r, 0);
            }
        }
    }

    /// Papers, shards, plaster and smoke after the attack. All of it lies flat.
    fn wreckage(&mut self, room: &Room, floor: f32) {
        self.b.phase = 2;
        let size = room.hi - room.lo;
        let n = (size.x * size.z * 1.1).clamp(10.0, 90.0) as i32;
        for i in 0..n {
            let p = Vec3::new(
                room.lo.x + 0.3 + self.b.f() * (size.x - 0.6).max(0.1),
                floor,
                room.lo.z + 0.3 + self.b.f() * (size.z - 0.6).max(0.1),
            );
            if !self.stand(p) {
                continue;
            }
            let yaw = self.b.f() * 6.3;
            match i % 5 {
                0 => {
                    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                    let rot = Quat::from_rotation_y(yaw) * flat;
                    let half = Vec3::new(0.10, 0.14, 0.003);
                    let at = p + Vec3::Y * 0.008;
                    self.glyph(Surface::Sign, Glyph::Squiggles, 0.66, at, half, rot);
                    self.paper_tone();
                }
                1 | 2 => {
                    // Splinters of cups and glass.
                    for _ in 0..4 {
                        let r = self.b.range(0.012, 0.045);
                        let o = Vec3::new(self.b.range(-0.25, 0.25), r * 0.4, self.b.f() * 0.4);
                        let rot = tumble(self.b.f() * 6.0, self.b.f() * 0.4, 0.2);
                        let half = Vec3::new(r, 0.004, r * 0.6);
                        self.b
                            .put(Shape::Cube, Surface::China, 0.80, p + o, half, rot);
                    }
                }
                _ => {
                    let r = self.b.range(0.03, 0.09);
                    let half = Vec3::new(r * 1.3, r * 0.5, r);
                    let rot = tumble(yaw, 0.2, 0.2);
                    let at = p + Vec3::Y * r * 0.4;
                    self.b
                        .put(Shape::Cube, Surface::Rubble, 0.46, at, half, rot);
                }
            }
        }
        self.b.phase = 0;
        if matches!(room.look, Look::Cafe | Look::Kitchen | Look::Tram) {
            for k in [0.25, 0.7] {
                let p = room.lo.lerp(room.hi, k);
                self.emit(Emit::Smoke, Vec3::new(p.x, floor + 0.5, p.z), 2);
            }
        }
    }

    /// Where a house next door reaches into a room, its bricks get the wall of the room.
    pub(super) fn house_in_room(&mut self) {
        let spec = self.spec;
        for i in 0..self.rooms.len() {
            let room = self.rooms[i].clone();
            if room.look == Look::Tram {
                continue;
            }
            let (lo, hi) = (room.lo + Vec3::Y * 0.12, room.hi);
            for bx in &spec.static_boxes {
                if !Part::of(&bx.name).is_some_and(|p| p.is_building()) {
                    continue;
                }
                let a = (bx.center - bx.half_extents).max(lo);
                let b = (bx.center + bx.half_extents).min(hi);
                if (b - a).min_element() < 0.05 {
                    continue;
                }
                for f in sides(bx) {
                    let (c, h) = ((a + b) * 0.5, (b - a) * 0.5);
                    let across = f.out.abs();
                    let plane = f.base * across + c * (Vec3::ONE - across);
                    if !room.holds(plane + f.out * 0.05) {
                        continue;
                    }
                    let half = h * (Vec3::ONE - across) + across * 0.006;
                    self.b.zone = i as u8 + 1;
                    self.b
                        .cube(Surface::RoomWall, 0.5, plane + f.out * 0.006, half);
                    let foot = Vec3::new(half.x + 0.01, 0.055, half.z + 0.01);
                    let at = Vec3::new(plane.x, lo.y + 0.055, plane.z) + f.out * 0.012;
                    self.b.cube(Surface::Timber, 0.24, at, foot);
                }
            }
        }
        self.b.zone = 0;
    }

    /// Outside of single rooms: pipes, meters and repairs, so no wall is blank.
    fn outer_walls(&mut self) {
        let spec = self.spec;
        let before = self.b.pieces.len();
        for bx in &spec.static_boxes {
            if Part::of(&bx.name) != Some(Part::RoomWall)
                || bx.center.y - bx.half_extents.y > 0.3
                || bx.center.y + bx.half_extents.y < 2.6
            {
                continue;
            }
            for f in sides(bx) {
                if f.half_len < 1.3 || self.room_at(f.at(0.0, bx.center.y, 0.2)).is_some() {
                    continue;
                }
                let n = (f.half_len * 2.0 / 3.4).floor().max(1.0) as i32;
                let w = f.half_len * 2.0 / n as f32;
                for i in 0..n {
                    let s = -f.half_len + (i as f32 + 0.5) * w;
                    if !self.open(&f, s) || !self.free(f.at(s, 0.0, 0.0), 0.6) {
                        continue;
                    }
                    if self.b.chance(0.5) {
                        self.services(&f, s, w);
                    } else {
                        self.repaired_wall(&f, s, w);
                    }
                }
            }
        }
        // A wall between the yard and a room has an outside only where no room is.
        let rooms = &self.rooms;
        let mut n = 0;
        self.b.pieces.retain(|p| {
            n += 1;
            n <= before || !rooms.iter().any(|r| hangs_in(p, r))
        });
    }

    // ---- furniture ----

    fn shelf(&mut self, bx: &StaticBoxSpec, look: Option<Look>) {
        let r = self.facing(bx);
        let (l, w) = (r.l, r.w);
        let steel = !matches!(look, Some(Look::Flat | Look::Cafe));
        let (board, tone) = if steel {
            (Surface::Metal, 0.34)
        } else {
            (Surface::Timber, 0.32)
        };
        for x in [-1.0, 1.0] {
            if steel {
                for z in [-1.0, 1.0] {
                    let at = [x * (l - 0.02), r.h * 0.5, z * (w - 0.02)];
                    self.bit(&r, board, 0.24, at, [0.02, r.h * 0.5, 0.02]);
                }
            } else {
                let at = [x * (l - 0.015), r.h * 0.5, 0.0];
                self.bit(&r, board, tone, at, [0.015, r.h * 0.5, w]);
            }
        }
        if !steel {
            let at = [0.0, r.h * 0.5, -w + 0.01];
            self.bit(&r, board, tone * 0.7, at, [l, r.h * 0.5, 0.01]);
        }
        let rows = (r.h / 0.42).round().max(2.0) as i32;
        let step = (r.h - 0.12) / (rows - 1) as f32;
        for k in 0..rows {
            let y = 0.10 + k as f32 * step;
            self.bit(&r, board, tone, [0.0, y, 0.0], [l - 0.02, 0.014, w]);
            if k + 1 < rows {
                self.goods(&r, y + 0.014, step - 0.05, look);
            }
        }
    }

    /// One row of whatever this owner keeps.
    fn goods(&mut self, r: &Frame, y: f32, room: f32, look: Option<Look>) {
        let home = look == Some(Look::Flat);
        let store = matches!(look, Some(Look::Store) | None);
        let boxes = store || look == Some(Look::Laundry);
        let mut x = -r.l + 0.08;
        while x < r.l - 0.14 {
            let z = self.b.range(-0.3, 0.3) * r.w;
            let pick = self.b.f();
            let h = room * self.b.range(0.45, 0.92);
            let tone = self.b.range(0.14, 0.62);
            let mut step = 0.13;
            if home && pick < 0.65 {
                let n = 3 + (self.b.f() * 6.0) as i32;
                for i in 0..n {
                    let bh = (room * self.b.range(0.30, 0.44)).min(0.15);
                    let t = self.b.range(0.012, 0.021);
                    let tone = self.b.range(0.12, 0.60);
                    let at = [x + i as f32 * 0.042, y + bh, z];
                    self.bit(r, Surface::Cloth, tone, at, [t, bh, 0.085]);
                }
                step = n as f32 * 0.042 + 0.05;
            } else if home && pick < 0.85 {
                // Framed photograph.
                let c = Self::spot(r, [x + 0.05, y + 0.09, z]);
                let rot = r.turn * Quat::from_rotation_x(-0.15);
                let half = Vec3::new(0.07, 0.09, 0.008);
                self.glyph(Surface::Sign, Glyph::Portrait, 0.66, c, half, rot);
                step = 0.2;
            } else if store && pick < 0.30 {
                let half = [0.15, h * 0.42, (r.w * 0.8).min(0.16)];
                let at = [x + 0.12, y + half[1], 0.0];
                self.bit(r, Surface::Sandbag, 0.44, at, half);
                step = 0.34;
            } else if boxes && pick < 0.62 {
                // Carton with a strip of tape.
                let half = [0.12, h * 0.45, (r.w * 0.75).min(0.17)];
                let at = [x + 0.10, y + half[1], 0.0];
                self.bit(r, Surface::Plain, 0.46, at, half);
                let tape = [0.02, half[1] + 0.002, half[2] + 0.002];
                self.bit(r, Surface::Cloth, 0.30, at, tape);
                step = 0.27;
            } else if pick < 0.80 {
                // Jar with a lid.
                let hh = (h * 0.4).min(0.10);
                self.can(r, Surface::China, tone, [x, y + hh, z], 0.045, hh);
                let lid = [x, y + hh * 2.0 + 0.008, z];
                self.can(r, Surface::Metal, 0.5, lid, 0.047, 0.010);
            } else {
                let hh = (h * 0.32).min(0.09);
                self.can(r, Surface::China, tone, [x, y + hh, z], 0.034, hh);
                let neck = [x, y + hh * 2.0 + 0.03, z];
                self.can(r, Surface::China, tone, neck, 0.012, 0.03);
                step = 0.10;
            }
            x += step + self.b.range(0.0, 0.07);
        }
    }

    fn bed(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        let (l, w) = (r.l, r.w);
        let top = r.h.clamp(0.3, 0.6);
        self.bit(&r, Surface::Timber, 0.30, [0.0, 0.22, 0.0], [l, 0.06, w]);
        for (x, h) in [(-l + 0.02, 0.92), (l - 0.02, 0.62)] {
            let half = [0.02, h * 0.5, w];
            self.bit(&r, Surface::Timber, 0.28, [x, h * 0.5, 0.0], half);
        }
        let half = [l - 0.05, 0.10, w - 0.03];
        self.bit(&r, Surface::Cloth, 0.74, [0.0, top - 0.10, 0.0], half);
        // Pillow with a dent, blanket thrown back by somebody in a hurry.
        let c = Self::spot(&r, [-l + 0.30, top + 0.05, 0.0]);
        let rot = r.turn * Quat::from_rotation_z(0.12);
        let half = Vec3::new(0.19, 0.055, w * 0.62);
        self.b.put(Shape::Cube, Surface::Cloth, WHITE, c, half, rot);
        // Knitted blanket with the top turned down, hanging over both sides.
        // In the medical tents they are all grey and the same.
        let (cover, tone) = if bx.name.contains("tent") {
            (Surface::Cloth, 0.34)
        } else {
            (Surface::Checker, 0.40)
        };
        let from = -l * 0.10;
        let half = [(l - from) * 0.5, 0.028, w + 0.012];
        let mid = (l + from) * 0.5 - 0.02;
        self.bit(&r, cover, tone, [mid, top + 0.022, 0.0], half);
        for z in [-1.0, 1.0] {
            let drop = self.b.range(0.10, 0.16);
            let at = [mid, top + 0.03 - drop, z * (w + 0.014)];
            self.bit(&r, cover, tone - 0.04, at, [half[0], drop, 0.010]);
        }
        let c = Self::spot(&r, [from + 0.05, top + 0.062, 0.02]);
        let rot = r.turn * tumble(0.05, 0.0, 0.07);
        let fold = Vec3::new(0.13, 0.022, w * 0.98);
        self.b.put(Shape::Cube, Surface::Cloth, 0.72, c, fold, rot);
        // Slippers where the feet land.
        for x in [0.0, 0.12] {
            let at = [from + x, 0.025, w + 0.22];
            self.bit(&r, Surface::Cloth, 0.28, at, [0.040, 0.025, 0.11]);
        }
    }

    fn sofa(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (l, w) = (r.l, r.w);
        let tone = 0.34;
        let half = [l, 0.13, w];
        self.bit(&r, Surface::Cloth, tone * 0.8, [0.0, 0.17, 0.0], half);
        let back = r.h.max(0.75) * 0.5;
        let at = [0.0, back + 0.04, -w + 0.10];
        self.bit(&r, Surface::Cloth, tone, at, [l, back, 0.10]);
        for x in [-1.0, 1.0] {
            let at = [x * (l - 0.08), 0.32, 0.0];
            self.bit(&r, Surface::Cloth, tone, at, [0.08, 0.28, w]);
        }
        let n = (l / 0.42).round().max(1.0) as i32;
        let cw = (l - 0.17) / n as f32;
        for i in 0..n {
            let at = [-l + 0.17 + (2 * i + 1) as f32 * cw, 0.36, 0.08];
            let half = [cw * 0.97, 0.075, w - 0.11];
            self.bit(&r, Surface::Cloth, tone * 1.15, at, half);
        }
        // Knitted blanket over the back, a cushion pushed into the corner.
        let at = [l * 0.35, 0.62, -w + 0.11];
        self.bit(&r, Surface::Checker, 0.36, at, [0.26, 0.24, 0.112]);
        let c = Self::spot(&r, [-l + 0.38, 0.58, -0.05]);
        let rot = r.turn * tumble(0.35, -0.35, 0.5);
        let half = Vec3::new(0.17, 0.17, 0.06);
        self.b.put(Shape::Cube, Surface::Cloth, 0.66, c, half, rot);
    }

    fn fridge(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let half = [l, h * 0.5 - 0.03, w - 0.02];
        let at = [0.0, h * 0.5 + 0.03, -0.02];
        self.bit(&r, Surface::Plain, WHITE, at, half);
        for (y0, y1) in [(0.08, h * 0.68), (h * 0.70, h - 0.02)] {
            let mid = (y0 + y1) * 0.5;
            let half = [l - 0.01, (y1 - y0) * 0.5, 0.022];
            let at = [0.0, mid, w - 0.01];
            self.bit(&r, Surface::Plain, WHITE * 1.05, at, half);
            let at = [-l + 0.06, mid, w + 0.03];
            self.bit(&r, Surface::Metal, 0.70, at, [0.012, 0.12, 0.014]);
        }
        // A child draws the family on the fridge door. Nobody has faces yet.
        for (i, (x, y)) in [(0.05, 0.98), (0.17, 0.60), (-0.12, 0.72), (0.0, 1.38)]
            .into_iter()
            .enumerate()
        {
            if y > h - 0.12 {
                continue;
            }
            let x = x * l / 0.3;
            let turn = r.turn * Quat::from_rotation_z(self.b.range(-0.12, 0.12));
            let c = Self::spot(&r, [x, y, w + 0.016]);
            let half = Vec3::new(0.10, 0.075, 0.003);
            if i == 3 {
                self.glyph(Surface::Sign, Glyph::Squiggles, 0.72, c, half, turn);
                self.paper_tone();
            } else {
                self.glyph(Surface::Sign, Glyph::Family, 0.72, c, half, turn);
            }
            let pin = [x, y + 0.06, w + 0.022];
            self.dial(&r, Surface::Plain, 0.12, pin, 0.012, 0.004);
        }
        // Bowl and a tin on top.
        self.can(&r, Surface::China, 0.6, [-0.1, h + 0.05, 0.0], 0.12, 0.05);
        self.can(&r, Surface::Metal, 0.4, [0.14, h + 0.08, -0.05], 0.06, 0.08);
    }

    fn stove(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let steel = Surface::Metal;
        let half = [l, h * 0.5, w - 0.01];
        self.bit(&r, Surface::Plain, 0.66, [0.0, h * 0.5, -0.01], half);
        let half = [l + 0.01, 0.012, w + 0.01];
        self.bit(&r, steel, 0.12, [0.0, h + 0.008, 0.0], half);
        let n = (l / 0.42).round().max(1.0) as i32;
        let hw = l / n as f32;
        for i in 0..n {
            let x = -l + (2 * i + 1) as f32 * hw;
            // Oven door with a window, a rail, and a towel on one of them.
            let door = [hw * 0.86, h * 0.30, 0.012];
            self.bit(&r, steel, 0.30, [x, h * 0.42, w + 0.004], door);
            let pane = [hw * 0.6, h * 0.15, 0.010];
            self.bit(&r, Surface::Pane, 0.5, [x, h * 0.42, w + 0.012], pane);
            let rail = [hw * 0.8, 0.010, 0.010];
            self.bit(&r, steel, 0.66, [x, h * 0.76, w + 0.045], rail);
            if i == 0 {
                let at = [x + 0.05, h * 0.56, w + 0.062];
                self.bit(&r, Surface::Cloth, 0.70, at, [0.10, h * 0.21, 0.006]);
            }
            for k in 0..4 {
                let at = [x + (k as f32 - 1.5) * hw * 0.42, h * 0.88, w + 0.012];
                self.dial(&r, steel, 0.10, at, 0.022, 0.016);
            }
            for (dx, dz) in [(-0.45, -0.42), (0.45, -0.42), (-0.45, 0.40), (0.45, 0.40)] {
                let at = [x + dx * hw, h + 0.026, dz * w];
                self.can(&r, steel, 0.07, at, 0.095, 0.008);
            }
            // Soup, and a kettle that was about to sing.
            let (px, pz) = (x - 0.45 * hw, -0.42 * w);
            self.can(&r, steel, 0.52, [px, h + 0.13, pz], 0.115, 0.095);
            self.can(&r, steel, 0.40, [px, h + 0.232, pz], 0.12, 0.008);
            self.can(&r, steel, 0.08, [px, h + 0.25, pz], 0.018, 0.012);
            self.emit(Emit::Steam, Self::spot(&r, [px, h + 0.27, pz]), 0);
            let (kx, kz) = (x + 0.45 * hw, 0.40 * w);
            self.can(&r, steel, 0.66, [kx, h + 0.10, kz], 0.09, 0.07);
            self.can(&r, steel, 0.56, [kx, h + 0.185, kz], 0.055, 0.018);
            for (a, b, tone, t) in [
                ([-0.07, 0.18], [0.07, 0.27], 0.10, 0.008),
                ([0.08, 0.10], [0.15, 0.17], 0.60, 0.012),
            ] {
                let a = Self::spot(&r, [kx + a[0], h + a[1], kz]);
                let b = Self::spot(&r, [kx + b[0], h + b[1], kz]);
                self.b.bar(steel, tone, a, b, t);
            }
        }
    }

    fn sink(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let steel = Surface::Metal;
        let half = [l, h * 0.46, w - 0.01];
        self.bit(&r, Surface::Timber, 0.42, [0.0, h * 0.46, -0.01], half);
        let n = (l * 2.0 / 0.5).round().max(1.0) as i32;
        let hw = l / n as f32;
        for i in 0..n {
            let x = -l + (2 * i + 1) as f32 * hw;
            let half = [hw - 0.012, h * 0.36, 0.010];
            self.bit(&r, Surface::Timber, 0.48, [x, h * 0.46, w + 0.002], half);
            let at = [x + hw * 0.7, h * 0.66, w + 0.022];
            self.dial(&r, steel, 0.66, at, 0.014, 0.012);
        }
        // Steel rim, dark basin, dishes drying beside it.
        let half = [l + 0.01, 0.022, w + 0.015];
        self.bit(&r, steel, 0.60, [0.0, h - 0.02, 0.0], half);
        let x0 = -l * 0.40;
        let half = [(l * 0.42).min(0.26), 0.004, w * 0.68];
        self.bit(&r, steel, 0.20, [x0, h + 0.003, 0.03], half);
        let foot = Self::spot(&r, [x0, h, -w * 0.78]);
        let neck = Self::spot(&r, [x0, h + 0.30, -w * 0.78]);
        let end = Self::spot(&r, [x0, h + 0.27, -w * 0.05]);
        self.b.bar(steel, 0.74, foot, neck, 0.014);
        self.b.bar(steel, 0.74, neck, end, 0.011);
        for x in [-0.08, 0.08] {
            self.can(&r, steel, 0.70, [x0 + x, h + 0.05, -w * 0.78], 0.018, 0.05);
        }
        self.emit(Emit::Tap, end - Vec3::Y * 0.02, 0);
        let rot = r.turn * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2 + 0.2);
        for i in 0..6 {
            let x = l * 0.25 + i as f32 * 0.055;
            if x > l - 0.08 {
                break;
            }
            let c = Self::spot(&r, [x, h + 0.11, 0.0]);
            let half = Vec3::new(0.10, 0.006, 0.10);
            self.b
                .put(Shape::Cylinder, Surface::China, WHITE, c, half, rot);
        }
        let at = [l * 0.25 + 0.14, h + 0.02, 0.0];
        self.bit(&r, steel, 0.5, at, [0.19, 0.012, 0.13]);
        self.cup(Self::spot(&r, [-l + 0.08, h, w * 0.5]), false);
    }

    fn washer(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (h, w) = (r.h, r.w);
        let n = (r.l * 2.0 / 0.66).round().max(1.0) as i32;
        let l = r.l / n as f32;
        for i in 0..n {
            let x = -r.l + (2 * i + 1) as f32 * l;
            let half = [l - 0.012, h * 0.5, w - 0.01];
            self.bit(&r, Surface::Plain, 0.70, [x, h * 0.5, -0.01], half);
            let half = [l - 0.03, 0.055, 0.008];
            self.bit(&r, Surface::Metal, 0.26, [x, h - 0.09, w], half);
            for k in 0..3 {
                let at = [x + (k as f32 - 0.4) * l * 0.45, h - 0.09, w + 0.012];
                self.dial(&r, Surface::Plain, 0.72, at, 0.024, 0.012);
            }
            let rad = (l * 0.66).min(h * 0.30);
            let y = h * 0.46;
            self.dial(&r, Surface::Metal, 0.62, [x, y, w + 0.004], rad, 0.020);
            let at = [x, y, w + 0.018];
            self.dial(&r, Surface::Pane, 0.9, at, rad * 0.76, 0.016);
            // Somebody's sock against the glass.
            let at = [x - rad * 0.2, y - rad * 0.35, w + 0.030];
            self.bit(&r, Surface::Cloth, 0.60, at, [rad * 0.3, 0.035, 0.006]);
            if i % 2 == 0 {
                // Basket of folded things.
                let half = [l * 0.7, 0.10, w * 0.6];
                self.bit(&r, Surface::Sandbag, 0.42, [x, h + 0.10, 0.0], half);
                for k in 0..3 {
                    let tone = self.b.range(0.35, 0.80);
                    let k = k as f32;
                    let half = [l * (0.62 - 0.05 * k), 0.022, w * 0.52];
                    let at = [x, h + 0.21 + k * 0.045, 0.0];
                    self.bit(&r, Surface::Cloth, tone, at, half);
                }
            } else {
                let at = [x + 0.1, h + 0.11, 0.0];
                self.can(&r, Surface::Plain, 0.60, at, 0.055, 0.11);
            }
        }
    }

    fn locker(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (h, w) = (r.h, r.w);
        let half = [r.l, h * 0.5, w - 0.01];
        self.bit(&r, Surface::CarPaint, 0.36, [0.0, h * 0.5, -0.01], half);
        let n = (r.l * 2.0 / 0.4).round().max(1.0) as i32;
        let l = r.l / n as f32;
        for i in 0..n {
            let x = -r.l + (2 * i + 1) as f32 * l;
            let half = [l - 0.012, h * 0.5 - 0.03, 0.012];
            self.bit(&r, Surface::CarPaint, 0.42, [x, h * 0.5, w + 0.002], half);
            for k in 0..4 {
                let at = [x, h * 0.84 + k as f32 * 0.035, w + 0.014];
                self.bit(&r, Surface::Metal, 0.08, at, [l * 0.5, 0.007, 0.004]);
            }
            let at = [x + l * 0.7, h * 0.52, w + 0.024];
            self.bit(&r, Surface::Metal, 0.70, at, [0.014, 0.05, 0.012]);
            let c = Self::spot(&r, [x, h * 0.74, w + 0.017]);
            let half = Vec3::new(0.07, 0.035, 0.003);
            self.glyph(Surface::Sign, Glyph::Squiggles, 0.70, c, half, r.turn);
            self.paper_tone();
        }
        let at = [-r.l * 0.4, h + 0.10, 0.0];
        self.bit(&r, Surface::Cloth, 0.28, at, [0.22, 0.10, w * 0.7]);
    }

    fn bin(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let (paint, tone) = (Surface::CarPaint, 0.26);
        let half = [l * 0.95, h * 0.40, w * 0.93];
        self.bit(&r, paint, tone, [0.0, h * 0.48, 0.0], half);
        for x in [-0.9, -0.3, 0.3, 0.9] {
            let at = [x * l * 0.9, h * 0.48, w * 0.94];
            self.bit(&r, paint, tone * 0.8, at, [0.02, h * 0.38, 0.02]);
        }
        let c = Self::spot(&r, [0.0, h * 0.95, 0.02]);
        let lid = r.turn * Quat::from_rotation_x(-0.10);
        let half = Vec3::new(l, 0.025, w * 1.02);
        self.b.put(Shape::Cube, paint, tone * 1.4, c, half, lid);
        let rot = r.turn * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        for (x, z) in [(-0.8, -0.8), (0.8, -0.8), (-0.8, 0.8), (0.8, 0.8)] {
            let c = Self::spot(&r, [x * l, 0.06, z * w]);
            let half = Vec3::new(0.06, 0.025, 0.06);
            self.b
                .put(Shape::Cylinder, Surface::Cloth, 0.08, c, half, rot);
        }
        // Bags on the lid.
        for i in 0..2 {
            let at = Self::spot(&r, [(i as f32 - 0.5) * l * 0.8, h * 0.95 + 0.14, -0.05]);
            let rot = tumble(self.b.f() * 6.0, 0.2, 0.15);
            let half = Vec3::new(0.18, 0.12, 0.15);
            self.b.put(Shape::Cube, Surface::Cloth, 0.10, at, half, rot);
        }
        let c = Self::spot(&r, [0.0, h * 0.5, w * 0.94 + 0.004]);
        let half = Vec3::new(l * 0.35, 0.16, 0.004);
        self.glyph(Surface::Mark, Glyph::Number, 0.70, c, half, r.turn);
    }

    /// Posts and striped tape between them.
    fn cordon(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        let n = (r.l * 2.0 / 1.8).round().max(1.0) as i32;
        for i in 0..=n {
            let x = -r.l + 2.0 * r.l * i as f32 / n as f32;
            self.can(&r, Surface::Metal, 0.30, [x, 0.03, 0.0], 0.15, 0.03);
            self.can(&r, Surface::Metal, 0.50, [x, 0.53, 0.0], 0.022, 0.50);
        }
        for y in [0.62, 0.95] {
            let c = Self::spot(&r, [0.0, y, 0.0]);
            let half = Vec3::new(r.l, 0.04, 0.004);
            self.glyph(Surface::Sign, Glyph::Hazard, 0.66, c, half, r.turn);
        }
    }

    fn grille(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        for x in [-1.0, 1.0] {
            let at = [x * (r.l + 0.02), r.h * 0.5, 0.0];
            self.bit(&r, Surface::Metal, 0.16, at, [0.03, r.h * 0.5 + 0.03, 0.05]);
        }
        let at = [0.0, r.h + 0.03, 0.0];
        self.bit(&r, Surface::Metal, 0.16, at, [r.l + 0.05, 0.03, 0.05]);
    }

    /// Frame around a doorway, only where the door sits in a wall.
    fn door_frame(&mut self, bx: &StaticBoxSpec, held: bool) {
        let r = Frame::new(bx, false);
        let held = held
            || [-1.0f32, 1.0].iter().all(|k| {
                let p = Self::spot(&r, [k * (r.l + 0.15), 1.0, 0.0]);
                self.spec.static_boxes.iter().any(|x| {
                    let d = (x.center - p).abs() - x.half_extents;
                    x.name != bx.name && x.half_extents.y > 0.9 && d.max_element() < 0.08
                })
            });
        if !held || r.h < 1.7 {
            return;
        }
        let deep = r.w.max(0.05) + 0.10;
        for x in [-1.0, 1.0] {
            let at = [x * (r.l + 0.035), r.h * 0.5, 0.0];
            self.bit(&r, Surface::Timber, 0.30, at, [0.035, r.h * 0.5, deep]);
        }
        let at = [0.0, r.h + 0.035, 0.0];
        self.bit(&r, Surface::Timber, 0.30, at, [r.l + 0.07, 0.035, deep]);
        // Door mat.
        let at = [0.0, 0.008, deep + 0.1];
        self.bit(&r, Surface::Cloth, 0.18, at, [r.l * 0.8, 0.010, 0.22]);
    }

    fn stairs(&mut self, bx: &StaticBoxSpec) {
        if bx.name.contains("rail") {
            return;
        }
        let top = bx.center.y + bx.half_extents.y - 0.012;
        // Worn edge on every side one can step up from.
        for f in sides(bx).into_iter().filter(|f| f.half_len > 0.4) {
            let half = f.half(f.half_len, 0.014, 0.008);
            self.b.cube(Surface::Metal, 0.30, f.at(0.0, top, 0.0), half);
        }
        // Handrail on the open sides of a flight: from this step to the next one up.
        let edge = bx.center.y + bx.half_extents.y;
        let next = self.spec.static_boxes.iter().find(|x| {
            let d = x.center - bx.center;
            let rise = x.center.y + x.half_extents.y - edge;
            Part::of(&x.name) == Some(Part::Stairs)
                && (0.03..0.3).contains(&rise)
                && Vec3::new(d.x, 0.0, d.z).length() < 0.6
        });
        let Some(next) = next else {
            return;
        };
        let go = next.center - bx.center;
        let run = Vec3::new(go.x, 0.0, go.z).normalize_or(Vec3::X);
        let side = Vec3::new(-run.z, 0.0, run.x);
        let wide = (side * bx.half_extents).length() - 0.05;
        let rise = Vec3::Y * (next.center.y + next.half_extents.y - edge) + run * go.dot(run);
        for k in [-1.0, 1.0] {
            let foot = Vec3::new(bx.center.x, edge, bx.center.z) + side * k * wide;
            let out = foot + side * k * 0.25 + Vec3::Y * 0.7;
            let walled = self.spec.static_boxes.iter().any(|x| {
                let d = (out - x.center).abs() - x.half_extents;
                d.max_element() < 0.0
            });
            let up = Vec3::Y * 0.92;
            if !walled {
                self.b.bar(Surface::Metal, 0.20, foot, foot + up, 0.010);
            }
            let rail = if walled { foot + side * k * 0.01 } else { foot };
            self.tube(Surface::Timber, 0.26, rail + up, rail + up + rise, 0.022);
        }
    }

    fn tram_seat(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let n = (r.l * 2.0 / 0.48).round().max(1.0) as i32;
        let l = r.l / n as f32;
        for i in 0..n {
            let x = -r.l + (2 * i + 1) as f32 * l;
            let half = [l - 0.02, 0.022, r.w * 0.85];
            self.bit(&r, Surface::Timber, 0.42, [x, 0.43, 0.03], half);
            let c = Self::spot(&r, [x, 0.74, -r.w * 0.82]);
            let rot = r.turn * Quat::from_rotation_x(-0.14);
            let half = Vec3::new(l - 0.02, 0.24, 0.018);
            self.b.put(Shape::Cube, Surface::Timber, 0.42, c, half, rot);
            let half = [0.025, 0.21, r.w * 0.5];
            self.bit(&r, Surface::Metal, 0.18, [x, 0.21, 0.0], half);
            let a = Self::spot(&r, [x - l + 0.03, 1.02, -r.w * 0.85]);
            let b = Self::spot(&r, [x + l - 0.03, 1.02, -r.w * 0.85]);
            self.b.bar(Surface::Metal, 0.62, a, b, 0.014);
        }
        if self.b.chance(0.35) {
            // A bag left behind.
            let half = [0.15, 0.11, 0.08];
            self.bit(&r, Surface::Cloth, 0.24, [0.0, 0.565, 0.05], half);
        }
    }

    /// Strip over the windows, with the adverts nobody has changed for three years.
    fn tram_band(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        let (l, w, h) = (r.l, r.w, r.h);
        self.bit(
            &r,
            Surface::CarPaint,
            0.54,
            [0.0, h * 0.5, 0.0],
            [l, h * 0.5, w],
        );
        let n = (l * 2.0 / 0.9).round().max(1.0) as i32;
        for i in 0..n {
            let x = -l + (2 * i + 1) as f32 * l / n as f32;
            for z in [-1.0f32, 1.0] {
                let c = Self::spot(&r, [x, h * 0.48, z * (w + 0.006)]);
                if self.room_at(c + r.turn * Vec3::Z * z * 0.1).is_none() {
                    continue;
                }
                let back = if z > 0.0 { 0.0 } else { std::f32::consts::PI };
                let turn = r.turn * Quat::from_rotation_y(back);
                let g =
                    [Glyph::Picture, Glyph::Bus, Glyph::Shelter, Glyph::Portrait][i as usize % 4];
                self.glyph(
                    Surface::Sign,
                    g,
                    0.62,
                    c,
                    Vec3::new(0.30, h * 0.36, 0.004),
                    turn,
                );
            }
        }
    }

    /// Side of a tram from inside: panel, window band, adverts.
    fn tram_wall(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        let (l, w, h) = (r.l, r.w, r.h);
        let paint = Surface::CarPaint;
        if h < 0.6 {
            self.tram_band(bx);
            return;
        }
        let low = 0.95f32.min(h);
        self.bit(&r, paint, 0.50, [0.0, low * 0.5, 0.0], [l, low * 0.5, w]);
        self.bit(
            &r,
            Surface::Metal,
            0.60,
            [0.0, low, 0.0],
            [l, 0.02, w + 0.03],
        );
        if h < 2.0 {
            return;
        }
        let head = 1.95;
        let half = [l, (h - head) * 0.5, w];
        self.bit(&r, paint, 0.54, [0.0, (head + h) * 0.5, 0.0], half);
        let n = (l * 2.0 / 1.3).round().max(1.0) as i32;
        for i in 0..=n {
            let x = (-l + 2.0 * l * i as f32 / n as f32).clamp(-l + 0.04, l - 0.04);
            let half = [0.04, (head - low) * 0.5, w];
            self.bit(&r, paint, 0.48, [x, (low + head) * 0.5, 0.0], half);
        }
        for i in 0..n {
            let x = -l + (2 * i + 1) as f32 * l / n as f32;
            for z in [-1.0f32, 1.0] {
                let c = Self::spot(&r, [x, head + 0.18, z * (w + 0.006)]);
                if self.room_at(c + r.turn * Vec3::Z * z * 0.1).is_none() {
                    continue;
                }
                let back = if z > 0.0 { 0.0 } else { std::f32::consts::PI };
                let turn = r.turn * Quat::from_rotation_y(back);
                let g = [Glyph::Picture, Glyph::Bus, Glyph::Shelter][i as usize % 3];
                let half = Vec3::new(0.32, 0.13, 0.004);
                self.glyph(Surface::Sign, g, 0.62, c, half, turn);
            }
        }
    }

    /// Curtains at home, blinds at work.
    fn window_dress(&mut self, bx: &StaticBoxSpec, look: Option<Look>) {
        let (c, h) = (bx.center, bx.half_extents);
        let across = if h.x >= h.z { Vec3::Z } else { Vec3::X };
        let Some((inward, i)) = [-across, across]
            .into_iter()
            .find_map(|out| self.room_at(c + out * 0.5).map(|i| (out, i)))
        else {
            return;
        };
        let look = look.unwrap_or(self.rooms[i].look);
        let wide = h.x.max(h.z);
        let along = Vec3::Y.cross(inward);
        let turn = Quat::from_rotation_y(inward.x.atan2(inward.z));
        let at = |s: f32, y: f32, d: f32| c + along * s + Vec3::Y * y + inward * d;
        if look == Look::Flat {
            let top = h.y + 0.12;
            let (a, b) = (at(-wide - 0.25, top, 0.24), at(wide + 0.25, top, 0.24));
            self.tube(Surface::Timber, 0.26, a, b, 0.016);
            for side in [-1.0, 1.0] {
                for k in 0..4 {
                    let s = side * (wide + 0.16 - k as f32 * 0.13);
                    let (d, tone) = if k % 2 == 0 {
                        (0.27, 0.62)
                    } else {
                        (0.22, 0.54)
                    };
                    let half = Vec3::new(0.075, top, 0.012);
                    let c = at(s, 0.0, d);
                    self.b
                        .put(Shape::Cube, Surface::Hanging, tone, c, half, turn);
                }
            }
            return;
        }
        let n = (h.y * 2.0 / 0.085) as i32;
        for k in (n as f32 * 0.35) as i32..n {
            let y = -h.y + (k as f32 + 0.5) * 0.085;
            // The last hand let one side slip.
            let rot = turn * Quat::from_rotation_z(0.03) * Quat::from_rotation_x(0.6);
            let half = Vec3::new(wide - 0.05, 0.004, 0.032);
            let c = at(0.0, y, 0.17);
            self.b.put(Shape::Cube, Surface::Plain, 0.62, c, half, rot);
        }
    }

    /// Boxes whose name says more than the kind of furniture. False: draw the usual piece.
    fn named_piece(&mut self, bx: &StaticBoxSpec, look: Option<Look>) -> bool {
        let n = bx.name.as_str();
        let furniture = [
            "locker_", "shelf_", "bin_", "stove_", "crate_", "tent_", "tram_", "stairs_",
        ];
        if !furniture.iter().any(|w| n.starts_with(w)) {
            return false;
        }
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let (steel, wood, cloth) = (Surface::Metal, Surface::Timber, Surface::Cloth);
        if has(&["fuse", "meter", "panel"]) {
            // Grey box with a lightning sign, three switches and its cables going up.
            self.bit(&r, steel, 0.38, [0.0, h * 0.5, -0.01], [l, h * 0.5, w]);
            let half = [l * 0.92, h * 0.46, 0.008];
            self.bit(&r, steel, 0.50, [0.0, h * 0.5, w + 0.004], half);
            let count = (l / 0.11).round().clamp(2.0, 6.0) as i32;
            for i in 0..count {
                let x = -l * 0.8 + 1.6 * l * (i as f32 + 0.5) / count as f32;
                self.bit(
                    &r,
                    Surface::Plain,
                    0.84,
                    [x, h * 0.40, w + 0.014],
                    [0.030, 0.050, 0.004],
                );
                let up = if i == 0 { 0.018 } else { -0.018 };
                self.bit(
                    &r,
                    steel,
                    0.08,
                    [x, h * 0.40 + up, w + 0.032],
                    [0.010, 0.022, 0.018],
                );
                self.bit(&r, cloth, 0.10, [x, h + 0.35, 0.0], [0.010, 0.35, 0.010]);
            }
            let c = Self::spot(&r, [0.0, h * 0.78, w + 0.014]);
            self.glyph(
                Surface::Sign,
                Glyph::Danger,
                0.70,
                c,
                Vec3::new(0.065, 0.055, 0.003),
                r.turn,
            );
        } else if n.starts_with("locker") && has(&["mail"]) {
            let (cols, rows) = (
                (l / 0.17).round().max(1.0) as i32,
                (h / 0.26).round().max(1.0) as i32,
            );
            for i in 0..cols * rows {
                let (hw, hh) = (l / cols as f32, h * 0.5 / rows as f32);
                let x = -l + (2 * (i % cols) + 1) as f32 * hw;
                let y = (2 * (i / cols) + 1) as f32 * hh;
                self.bit(
                    &r,
                    Surface::CarPaint,
                    0.40,
                    [x, y, 0.0],
                    [hw * 0.95, hh * 0.93, w],
                );
                self.bit(
                    &r,
                    steel,
                    0.05,
                    [x, y + hh * 0.5, w + 0.001],
                    [hw * 0.65, 0.009, 0.002],
                );
                let c = Self::spot(&r, [x, y - hh * 0.35, w + 0.003]);
                self.glyph(
                    Surface::Sign,
                    Glyph::Squiggles,
                    0.72,
                    c,
                    Vec3::new(hw * 0.4, 0.022, 0.002),
                    r.turn,
                );
                self.paper_tone();
                if i == cols + 1 {
                    for k in 0..4 {
                        let lean = r.turn * Quat::from_rotation_z(-0.3 + 0.2 * k as f32);
                        let c =
                            Self::spot(&r, [x - 0.04 + 0.03 * k as f32, y + hh * 0.9, w + 0.012]);
                        self.glyph(
                            Surface::Sign,
                            Glyph::Squiggles,
                            0.74,
                            c,
                            Vec3::new(0.05, 0.075, 0.003),
                            lean,
                        );
                        self.paper_tone();
                    }
                }
            }
        } else if n.starts_with("locker") && has(&["radio"]) {
            self.bit(&r, wood, 0.30, [0.0, h * 0.5, 0.0], [l, h * 0.5, w]);
            self.bit(
                &r,
                cloth,
                0.46,
                [-l * 0.3, h * 0.5, w + 0.003],
                [l * 0.55, h * 0.36, 0.004],
            );
            self.dial(
                &r,
                Surface::China,
                0.80,
                [l * 0.6, h * 0.64, w + 0.008],
                h * 0.17,
                0.008,
            );
            self.dial(
                &r,
                steel,
                0.10,
                [l * 0.6, h * 0.25, w + 0.012],
                0.022,
                0.014,
            );
            let (a, b) = (
                Self::spot(&r, [l * 0.8, h, 0.0]),
                Self::spot(&r, [l * 1.5, h + 0.55, -0.05]),
            );
            self.b.bar(steel, 0.66, a, b, 0.004);
            self.emit(Emit::Dial, Self::spot(&r, [l * 0.6, h * 0.64, w + 0.03]), 0);
        } else if has(&["wardrobe"]) {
            self.bit(
                &r,
                wood,
                0.30,
                [0.0, h * 0.5, -0.01],
                [l, h * 0.5, w - 0.01],
            );
            self.bit(
                &r,
                wood,
                0.22,
                [0.0, h + 0.02, 0.0],
                [l + 0.03, 0.02, w + 0.02],
            );
            for x in [-1.0, 1.0] {
                let half = [l * 0.47, h * 0.45, 0.010];
                self.bit(&r, wood, 0.38, [x * l * 0.49, h * 0.52, w], half);
                let half = [l * 0.34, h * 0.18, 0.006];
                for y in [0.30, 0.74] {
                    self.bit(&r, wood, 0.30, [x * l * 0.49, h * y, w + 0.010], half);
                }
                self.dial(
                    &r,
                    steel,
                    0.66,
                    [x * l * 0.08, h * 0.52, w + 0.022],
                    0.014,
                    0.014,
                );
            }
            // Suitcase on top, packed since the last siren.
            self.bit(
                &r,
                cloth,
                0.24,
                [0.0, h + 0.15, 0.0],
                [l * 0.6, 0.11, w * 0.7],
            );
            self.bit(
                &r,
                steel,
                0.6,
                [0.0, h + 0.15, w * 0.7 + 0.004],
                [0.06, 0.012, 0.006],
            );
        } else if has(&["keyboard"]) {
            self.bit(&r, wood, 0.26, [0.0, h * 0.5, 0.0], [l, h * 0.5, 0.012]);
            self.bit(
                &r,
                wood,
                0.46,
                [0.0, h * 0.5, 0.008],
                [l * 0.95, h * 0.44, 0.010],
            );
            for i in 0..12 {
                let x = -l * 0.82 + (i % 6) as f32 * l * 0.328;
                let y = h * if i < 6 { 0.78 } else { 0.38 };
                self.bit(&r, steel, 0.7, [x, y, 0.034], [0.004, 0.004, 0.016]);
                self.bit(
                    &r,
                    Surface::Plain,
                    0.74,
                    [x, y + 0.045, 0.019],
                    [0.024, 0.012, 0.002],
                );
                // Most hooks are empty: their people have the keys with them.
                if i % 4 == 1 {
                    self.bit(
                        &r,
                        steel,
                        0.46,
                        [x, y - 0.045, 0.036],
                        [0.005, 0.035, 0.003],
                    );
                }
            }
        } else if has(&["shoes"]) {
            self.bit(&r, wood, 0.30, [0.0, h * 0.45, 0.0], [l, 0.012, w]);
            for x in [-1.0, 1.0] {
                self.bit(
                    &r,
                    wood,
                    0.26,
                    [x * (l - 0.01), h * 0.5, 0.0],
                    [0.012, h * 0.5, w],
                );
            }
            let pairs = (l / 0.13).floor().max(1.0) as i32;
            for i in 0..pairs * 2 {
                let x = -l + 0.13 + (i % pairs) as f32 * 2.0 * (l - 0.05) / pairs as f32;
                let y = if i < pairs { 0.0 } else { h * 0.45 + 0.012 };
                let (long, tone) = (self.b.range(0.08, 0.13), self.b.range(0.08, 0.5));
                for k in [-0.045, 0.045] {
                    self.bit(
                        &r,
                        cloth,
                        tone,
                        [x + k, y + 0.03, 0.02],
                        [0.036, 0.03, long],
                    );
                    self.bit(
                        &r,
                        cloth,
                        tone,
                        [x + k, y + 0.075, -0.05],
                        [0.034, 0.03, long * 0.45],
                    );
                }
            }
        } else if n.starts_with("locker") && has(&["gas"]) {
            for x in [-0.5, 0.5] {
                let x = x * l;
                self.can(
                    &r,
                    Surface::CarPaint,
                    0.46,
                    [x, h * 0.44, 0.0],
                    l * 0.42,
                    h * 0.42,
                );
                self.can(
                    &r,
                    Surface::CarPaint,
                    0.50,
                    [x, h * 0.90, 0.0],
                    l * 0.28,
                    h * 0.05,
                );
                self.can(&r, steel, 0.5, [x, h * 0.97, 0.0], 0.02, 0.05);
            }
            self.bit(&r, steel, 0.24, [0.0, h * 0.6, w * 0.3], [l, 0.02, 0.01]);
        } else if has(&["desk"]) {
            self.bit(&r, wood, 0.42, [0.0, h - 0.02, 0.0], [l, 0.02, w]);
            for x in [-1.0, 1.0] {
                self.bit(
                    &r,
                    wood,
                    0.34,
                    [x * (l - 0.03), h * 0.5, 0.0],
                    [0.02, h * 0.5, w * 0.9],
                );
            }
            self.bit(
                &r,
                wood,
                0.34,
                [l * 0.5, h * 0.72, 0.0],
                [l * 0.42, h * 0.2, w * 0.86],
            );
            // Homework, a globe, a lamp with a bent neck.
            for (x, turn) in [(-0.35, 0.2), (-0.1, -0.15)] {
                let c = Self::spot(&r, [x, h + 0.004, 0.06]);
                let rot = r.turn
                    * Quat::from_rotation_y(turn)
                    * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                self.glyph(
                    Surface::Sign,
                    Glyph::Squiggles,
                    0.74,
                    c,
                    Vec3::new(0.09, 0.13, 0.003),
                    rot,
                );
                self.paper_tone();
            }
            self.goods(&r, h, 0.34, Some(Look::Flat));
            let foot = Self::spot(&r, [l * 0.75, h, -w * 0.4]);
            let elbow = Self::spot(&r, [l * 0.85, h + 0.30, -w * 0.5]);
            let head = Self::spot(&r, [l * 0.5, h + 0.42, 0.0]);
            self.b.bar(steel, 0.2, foot, elbow, 0.009);
            self.b.bar(steel, 0.2, elbow, head, 0.009);
            self.round(steel, 0.22, head, 0.07, 0.035);
        } else if n.starts_with("shelf") && has(&["pans"]) {
            let (a, b) = (
                Self::spot(&r, [-l, h * 0.5, 0.0]),
                Self::spot(&r, [l, h * 0.5, 0.0]),
            );
            self.tube(steel, 0.6, a, b, 0.012);
            for i in 0..6 {
                let x = -l * 0.85 + i as f32 * l * 0.34;
                let rad = 0.13 - 0.013 * i as f32;
                self.bit(&r, steel, 0.5, [x, -0.06, 0.0], [0.006, 0.10, 0.006]);
                self.dial(
                    &r,
                    steel,
                    0.16 + 0.1 * (i % 3) as f32,
                    [x, -0.16 - rad, 0.0],
                    rad,
                    0.03,
                );
            }
            for x in [-1.0, 1.0] {
                let (a, b) = (
                    Self::spot(&r, [x * l, h * 0.5, 0.0]),
                    Self::spot(&r, [x * l, 1.0, 0.0]),
                );
                self.b.bar(steel, 0.2, a, b, 0.006);
            }
        } else if has(&["bench"]) {
            for z in [-0.6, 0.0, 0.6] {
                self.bit(&r, wood, 0.42, [0.0, h - 0.02, z * w], [l, 0.018, w * 0.26]);
            }
            for x in [-0.8, 0.8] {
                self.bit(
                    &r,
                    steel,
                    0.20,
                    [x * l, h * 0.5 - 0.02, 0.0],
                    [0.03, h * 0.5 - 0.02, w * 0.9],
                );
            }
        } else if has(&["pram"]) {
            self.bit(
                &r,
                cloth,
                0.28,
                [0.0, h * 0.62, 0.0],
                [l * 0.9, h * 0.20, w * 0.85],
            );
            self.bit(
                &r,
                cloth,
                0.66,
                [0.0, h * 0.84, 0.05],
                [l * 0.7, 0.03, w * 0.6],
            );
            for k in 0..3 {
                let rot = r.turn * Quat::from_rotation_z(0.35 + 0.35 * k as f32);
                let c = Self::spot(
                    &r,
                    [-l * 0.75 + 0.07 * k as f32, h * 0.98 + 0.05 * k as f32, 0.0],
                );
                self.b.put(
                    Shape::Cube,
                    cloth,
                    0.24,
                    c,
                    Vec3::new(0.02, 0.16, w * 0.85),
                    rot,
                );
            }
            let flat = r.turn * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
            for (x, z) in [(-0.7, -1.0), (0.7, -1.0), (-0.7, 1.0), (0.7, 1.0)] {
                let c = Self::spot(&r, [x * l, h * 0.19, z * w * 0.8]);
                let wheel = Vec3::new(h * 0.19, 0.012, h * 0.19);
                self.b.put(Shape::Cylinder, steel, 0.14, c, wheel, flat);
            }
            let (a, b) = (
                Self::spot(&r, [l * 0.8, h * 0.7, 0.0]),
                Self::spot(&r, [l * 1.25, h * 1.15, 0.0]),
            );
            self.b.bar(steel, 0.6, a, b, 0.012);
        } else if has(&["plant"]) {
            self.can(&r, Surface::China, 0.44, [0.0, 0.17, 0.0], l.min(0.2), 0.17);
            for k in 0..5 {
                let a = k as f32 * 1.3;
                let p = [a.cos() * 0.09, 0.32 + 0.16 * (k % 3) as f32, a.sin() * 0.09];
                let c = Self::spot(&r, p);
                self.plant(c, h * 0.8);
            }
        } else if has(&["basket"]) {
            self.bit(
                &r,
                Surface::Sandbag,
                0.42,
                [0.0, h * 0.45, 0.0],
                [l, h * 0.45, w],
            );
            for k in 0..4 {
                let rot = tumble(self.b.f() * 6.0, 0.3, 0.3);
                let at = [
                    self.b.range(-0.4, 0.4) * l,
                    h * (0.9 + 0.07 * k as f32),
                    self.b.range(-0.3, 0.3) * w,
                ];
                let tone = self.b.range(0.3, 0.8);
                let c = Self::spot(&r, at);
                self.b.put(
                    Shape::Cube,
                    cloth,
                    tone,
                    c,
                    Vec3::new(l * 0.5, 0.035, w * 0.5),
                    rot,
                );
            }
        } else if has(&["toys"]) {
            self.bit(&r, wood, 0.44, [0.0, h * 0.5, 0.0], [l, h * 0.5, w]);
            for k in 0..7 {
                let tone = self.b.range(0.2, 0.84);
                let at = [
                    self.b.range(-1.0, 1.0) * l,
                    h + 0.03,
                    self.b.range(-0.8, 0.8) * w,
                ];
                let rot = tumble(self.b.f() * 6.0, 0.4, 0.2);
                let c = Self::spot(&r, at);
                let half = Vec3::splat(self.b.range(0.025, 0.05));
                let shape = if k % 3 == 0 {
                    Shape::Cylinder
                } else {
                    Shape::Cube
                };
                self.b.put(shape, Surface::China, tone, c, half, rot);
            }
            // Wooden tram on the floor, cars of matchboxes.
            for k in 0..3 {
                let at = [l + 0.16 + 0.19 * k as f32, 0.05, w + 0.06];
                self.bit(
                    &r,
                    wood,
                    if k == 0 { 0.26 } else { 0.5 },
                    at,
                    [0.08, 0.045, 0.04],
                );
            }
        } else if has(&["_bag"]) {
            self.bit(&r, cloth, 0.30, [0.0, h * 0.42, 0.0], [l, h * 0.42, w]);
            self.bit(
                &r,
                cloth,
                0.22,
                [0.0, h * 0.88, 0.0],
                [l * 0.8, h * 0.12, w * 0.7],
            );
            self.bit(
                &r,
                steel,
                0.6,
                [0.0, h * 0.72, w + 0.004],
                [0.04, 0.012, 0.006],
            );
            for x in [-0.4, 0.4] {
                self.bit(
                    &r,
                    cloth,
                    0.16,
                    [x * l, h * 0.5, w + 0.006],
                    [0.018, h * 0.45, 0.006],
                );
            }
        } else if n.starts_with("stove") && has(&["pot"]) {
            // `stove` has a pot of its own when this one stands on it.
            let held = self.spec.static_boxes.iter().any(|x| {
                let d = (x.center - bx.center).abs() - x.half_extents;
                Part::of(&x.name) == Some(Part::Stove) && x.name != *n && d.x < 0.0 && d.z < 0.0
            });
            if !held {
                self.can(&r, steel, 0.5, [0.0, h * 0.5, 0.0], l, h * 0.5);
            }
        } else if n.starts_with("stairs") && has(&["puddle"]) {
            self.round(Surface::Pane, 0.6, bx.center, l.min(0.45), 0.003);
            self.round(
                Surface::Pane,
                0.6,
                bx.center + r.turn * Vec3::X * l * 0.5,
                w * 0.6,
                0.0025,
            );
        } else if n.starts_with("tent") && has(&["kite"]) {
            let rot = r.turn * Quat::from_rotation_z(std::f32::consts::FRAC_PI_4 + 0.1);
            self.b.put(
                Shape::Cube,
                cloth,
                0.74,
                bx.center,
                Vec3::new(l * 0.7, h * 0.35, 0.006),
                rot,
            );
            let (a, b) = (
                Self::spot(&r, [-0.05, 0.02, 0.01]),
                Self::spot(&r, [0.05, h, 0.01]),
            );
            self.b.bar(wood, 0.3, a, b, 0.006);
            for k in 0..5 {
                let at = [-0.06 - 0.05 * k as f32, -0.08 - 0.10 * k as f32, 0.01];
                self.bit(
                    &r,
                    cloth,
                    if k % 2 == 0 { 0.3 } else { 0.8 },
                    at,
                    [0.035, 0.014, 0.004],
                );
            }
        } else if n.starts_with("tent") && w < 0.05 && h > 0.5 {
            // A sheet on a line, moving.
            let c = bx.center;
            let tone = self.b.range(0.66, 0.76);
            self.b.put(
                Shape::Cube,
                Surface::Hanging,
                tone,
                c,
                Vec3::new(l, h * 0.5, 0.012),
                r.turn,
            );
        } else {
            let _ = look;
            return false;
        }
        true
    }

    /// Table of somebody who repairs things, sews, or studies.
    fn workbench(&mut self, bx: &StaticBoxSpec, owner: u8) {
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let (steel, wood) = (Surface::Metal, Surface::Timber);
        self.bit(&r, wood, 0.34, [0.0, h - 0.025, 0.0], [l, 0.025, w]);
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            self.bit(
                &r,
                wood,
                0.28,
                [x * (l - 0.05), h * 0.5, z * (w - 0.05)],
                [0.03, h * 0.5, 0.03],
            );
        }
        match owner {
            4 => {
                // Sewing machine with a half-finished coat under the needle.
                self.bit(&r, steel, 0.10, [0.0, h + 0.03, 0.0], [0.20, 0.03, 0.08]);
                self.bit(&r, steel, 0.10, [0.15, h + 0.14, 0.0], [0.035, 0.09, 0.05]);
                self.bit(&r, steel, 0.10, [0.0, h + 0.24, 0.0], [0.19, 0.035, 0.04]);
                self.bit(&r, steel, 0.10, [-0.15, h + 0.17, 0.0], [0.025, 0.05, 0.03]);
                self.bit(
                    &r,
                    Surface::Cloth,
                    0.50,
                    [-0.24, h + 0.07, 0.06],
                    [0.20, 0.012, 0.18],
                );
            }
            _ => {
                // A radio in pieces under a magnifier.
                self.bit(
                    &r,
                    wood,
                    0.24,
                    [-l * 0.35, h + 0.09, -0.05],
                    [0.15, 0.09, 0.08],
                );
                for i in 0..9 {
                    let at = [
                        self.b.range(-0.1, 0.85) * l,
                        h + 0.012,
                        self.b.range(-0.7, 0.7) * w,
                    ];
                    let (tone, rad) = (self.b.range(0.3, 0.8), self.b.range(0.010, 0.030));
                    if i % 2 == 0 {
                        self.can(&r, steel, tone, at, rad, 0.012);
                    } else {
                        self.bit(&r, steel, tone, at, [rad * 1.4, 0.010, rad]);
                    }
                }
                let (a, b) = (
                    Self::spot(&r, [l * 0.7, h, -w * 0.6]),
                    Self::spot(&r, [l * 0.3, h + 0.32, 0.0]),
                );
                self.b.bar(steel, 0.3, a, b, 0.008);
                self.round(steel, 0.5, b, 0.065, 0.008);
                self.cup(Self::spot(&r, [l * 0.8, h, w * 0.5]), false);
            }
        }
    }

    /// Steel table of a kitchen: dough, knives, half-chopped onions.
    fn worktop(&mut self, bx: &StaticBoxSpec) {
        let r = self.facing(bx);
        let (l, w, h) = (r.l, r.w, r.h);
        let steel = Surface::Metal;
        if h < 0.5 || l < 0.4 {
            // Dough under a towel.
            self.bit(
                &r,
                Surface::Sandbag,
                0.60,
                [0.0, h * 0.35, 0.0],
                [l * 0.7, h * 0.4, w * 0.7],
            );
            self.bit(
                &r,
                Surface::Checker,
                0.42,
                [0.05, h * 0.8, 0.0],
                [l * 0.6, 0.006, w * 0.8],
            );
            return;
        }
        self.bit(&r, steel, 0.62, [0.0, h - 0.02, 0.0], [l, 0.02, w]);
        self.bit(
            &r,
            steel,
            0.46,
            [0.0, 0.22, 0.0],
            [l - 0.05, 0.012, w - 0.05],
        );
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            self.bit(
                &r,
                steel,
                0.50,
                [x * (l - 0.04), h * 0.5, z * (w - 0.04)],
                [0.022, h * 0.5, 0.022],
            );
        }
        self.goods(&r, 0.232, 0.40, Some(Look::Kitchen));
        let x0 = l * 0.45;
        self.bit(
            &r,
            Surface::Timber,
            0.50,
            [x0, h + 0.014, 0.05],
            [0.20, 0.014, 0.14],
        );
        for _ in 0..12 {
            let at = [
                x0 + self.b.range(-0.15, 0.08),
                h + 0.036,
                0.05 + self.b.range(-0.1, 0.1),
            ];
            let rad = self.b.range(0.008, 0.016);
            self.bit(&r, Surface::China, 0.84, at, [rad, 0.007, rad]);
        }
        self.can(
            &r,
            Surface::China,
            0.74,
            [x0 + 0.06, h + 0.06, 0.10],
            0.038,
            0.034,
        );
        self.bit(
            &r,
            steel,
            0.80,
            [x0 + 0.13, h + 0.032, 0.02],
            [0.018, 0.002, 0.10],
        );
        self.bit(
            &r,
            Surface::Timber,
            0.16,
            [x0 + 0.13, h + 0.034, 0.16],
            [0.012, 0.008, 0.05],
        );
        self.can(&r, steel, 0.60, [-l * 0.75, h + 0.08, -w * 0.3], 0.13, 0.08);
    }

    /// Long tram window: thin steel frame, leather straps above it.
    fn tram_window(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        let (l, h) = (r.l, r.h);
        let n = (l * 2.0 / 1.4).round().max(1.0) as i32;
        for i in 0..=n {
            let x = (-l + 2.0 * l * i as f32 / n as f32).clamp(-l + 0.03, l - 0.03);
            self.bit(
                &r,
                Surface::CarPaint,
                0.46,
                [x, h * 0.5, 0.0],
                [0.035, h * 0.5, 0.05],
            );
        }
        for y in [0.02, h - 0.02] {
            self.bit(&r, Surface::Metal, 0.56, [0.0, y, 0.0], [l, 0.02, 0.055]);
        }
        let Some(side) = [-0.4, 0.4]
            .into_iter()
            .find(|z| self.room_at(Self::spot(&r, [0.0, h * 0.5, *z])).is_some())
        else {
            return;
        };
        let (a, b) = (
            Self::spot(&r, [-l, h + 0.12, side]),
            Self::spot(&r, [l, h + 0.12, side]),
        );
        self.tube(Surface::Metal, 0.66, a, b, 0.014);
        for i in 0..(l / 0.4) as i32 {
            let c = Self::spot(&r, [-l + 0.3 + i as f32 * 0.8, h + 0.01, side]);
            self.b.put(
                Shape::Cube,
                Surface::Hanging,
                0.16,
                c,
                Vec3::new(0.016, 0.10, 0.006),
                r.turn,
            );
            self.b.put(
                Shape::Cube,
                Surface::Hanging,
                0.60,
                c - Vec3::Y * 0.11,
                Vec3::new(0.05, 0.014, 0.010),
                r.turn,
            );
        }
    }

    /// Dinner for three, still warm.
    fn dinner(&mut self, bx: &StaticBoxSpec) {
        let r = Frame::new(bx, false);
        let (l, w, top) = (r.l, r.w, r.h);
        self.bit(
            &r,
            Surface::Timber,
            0.42,
            [0.0, top - 0.02, 0.0],
            [l, 0.02, w],
        );
        for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let at = [x * (l - 0.05), top * 0.5, z * (w - 0.05)];
            self.bit(&r, Surface::Timber, 0.36, at, [0.028, top * 0.5, 0.028]);
        }
        // Cloth with a hem over the edge.
        let half = [l * 0.86, 0.004, w + 0.004];
        self.bit(&r, Surface::Checker, 0.42, [0.0, top + 0.003, 0.0], half);
        for z in [-1.0, 1.0] {
            let at = [0.0, top - 0.09, z * (w + 0.006)];
            self.bit(&r, Surface::Checker, 0.42, at, [l * 0.86, 0.095, 0.004]);
        }
        let y0 = top + 0.008;
        for (i, (x, z)) in [(-0.55, 0.62), (0.45, 0.62), (0.0, -0.62)]
            .into_iter()
            .enumerate()
        {
            let (x, z) = (x * l, z * w);
            self.can(&r, Surface::China, 0.80, [x, y0 + 0.008, z], 0.125, 0.008);
            self.can(&r, Surface::China, 0.84, [x, y0 + 0.032, z], 0.085, 0.022);
            self.can(&r, Surface::China, 0.30, [x, y0 + 0.054, z], 0.074, 0.002);
            // The third bowl is a child's: its spoon is smaller.
            let long = if i == 2 { 0.055 } else { 0.085 };
            let at = [x + 0.16, y0 + 0.006, z];
            self.bit(&r, Surface::Metal, 0.7, at, [0.010, 0.004, long]);
            self.emit(Emit::Steam, Self::spot(&r, [x, y0 + 0.07, z]), 0);
        }
        // Loaf with two slices off it, a jug, a cup.
        let at = [-0.1 * l, y0 + 0.05, 0.0];
        self.bit(&r, Surface::Sandbag, 0.40, at, [0.12, 0.05, 0.06]);
        for k in 0..2 {
            let at = [-0.1 * l + 0.16 + 0.05 * k as f32, y0 + 0.012, 0.01];
            self.bit(&r, Surface::Sandbag, 0.56, at, [0.05, 0.010, 0.055]);
        }
        let at = [0.42 * l, y0 + 0.09, -0.1 * w];
        self.can(&r, Surface::China, 0.60, at, 0.055, 0.09);
        self.cup(Self::spot(&r, [-0.75 * l, y0, 0.0]), true);
    }

    // ---- on the walls ----

    /// Things past number 7 of [`City::wall_piece`]: homes, kitchens, corridors.
    pub(super) fn home_piece(&mut self, f: &Face, s: f32, what: u8) {
        let steel = Surface::Metal;
        let top = f.top;
        match what {
            8 => {
                // Pans on a rail, biggest first, and knives on a strip under it.
                let (a, b) = (f.at(s - 0.62, 1.95, 0.07), f.at(s + 0.62, 1.95, 0.07));
                self.tube(steel, 0.60, a, b, 0.011);
                let out = Quat::from_rotation_arc(Vec3::Y, f.out);
                for i in 0..5 {
                    let x = s - 0.50 + i as f32 * 0.25;
                    let r = 0.135 - i as f32 * 0.016;
                    let y = 1.95 - 0.24 - r;
                    let (a, b) = (f.at(x, 1.95, 0.075), f.at(x, y + r, 0.075));
                    self.b.bar(steel, 0.12, a, b, 0.010);
                    let tone = 0.14 + 0.09 * (i % 3) as f32;
                    let half = Vec3::new(r, 0.028, r);
                    let c = f.at(x, y, 0.075);
                    self.b.put(Shape::Cylinder, steel, tone, c, half, out);
                }
                let half = f.half(0.36, 0.022, 0.012);
                self.b.cube(steel, 0.14, f.at(s, 1.36, 0.014), half);
                for i in 0..6 {
                    let x = s - 0.29 + i as f32 * 0.115;
                    let l = self.b.range(0.06, 0.12);
                    let half = f.half(0.014, l, 0.002);
                    self.b.cube(steel, 0.76, f.at(x, 1.37 - l, 0.030), half);
                    let half = f.half(0.011, 0.05, 0.010);
                    self.b
                        .cube(Surface::Timber, 0.18, f.at(x, 1.42, 0.032), half);
                }
            }
            9 | 12 => {
                // Two shelves of jars, or of soap and folded towels.
                for y in [1.35, 1.72] {
                    let half = f.half(0.66, 0.014, 0.12);
                    self.b.cube(Surface::Timber, 0.34, f.at(s, y, 0.12), half);
                    for x in [-0.5, 0.5] {
                        let a = f.at(s + x, y - 0.12, 0.01);
                        let b = f.at(s + x, y - 0.01, 0.20);
                        self.b.bar(steel, 0.16, a, b, 0.009);
                    }
                    let mut x = -0.58;
                    while x < 0.58 {
                        if what == 12 && self.b.chance(0.4) {
                            for k in 0..3 {
                                let tone = self.b.range(0.40, 0.80);
                                let c = f.at(s + x + 0.06, y + 0.04 + 0.05 * k as f32, 0.12);
                                self.b
                                    .cube(Surface::Cloth, tone, c, f.half(0.11, 0.024, 0.09));
                            }
                            x += 0.27;
                            continue;
                        }
                        let hh = self.b.range(0.05, 0.10);
                        let tone = self.b.range(0.18, 0.72);
                        let c = f.at(s + x, y + 0.014 + hh, 0.12);
                        self.round(Surface::China, tone, c, 0.046, hh);
                        self.round(steel, 0.5, c + Vec3::Y * (hh + 0.008), 0.048, 0.009);
                        x += 0.125;
                    }
                }
            }
            10 => {
                // Riser pipes with a valve. One of them has dripped for years.
                for (x, r) in [(-0.22, 0.045), (0.0, 0.032), (0.16, 0.022)] {
                    let (a, b) = (f.at(s + x, 0.0, 0.08), f.at(s + x, top, 0.08));
                    self.tube(steel, 0.34, a, b, r);
                    for y in [0.5, 1.9] {
                        let half = f.half(r + 0.02, 0.018, 0.05);
                        self.b.cube(steel, 0.16, f.at(s + x, y, 0.05), half);
                    }
                }
                let c = f.at(s - 0.22, 1.25, 0.17);
                let rot = Quat::from_rotation_arc(Vec3::Y, f.out);
                let half = Vec3::new(0.085, 0.012, 0.085);
                self.b.put(Shape::Cylinder, steel, 0.12, c, half, rot);
                self.b.bar(steel, 0.2, f.at(s - 0.22, 1.25, 0.08), c, 0.014);
                self.emit(Emit::Drip, f.at(s - 0.22, 1.16, 0.14), 0);
                self.sign(f, s + 0.42, 1.5, 0.012, Glyph::Danger, 0.12, 0.11, 0.6);
            }
            11 => {
                // Letterboxes. One is full: its owner has not come home.
                for i in 0..12 {
                    let x = s - 0.48 + (i % 4) as f32 * 0.32;
                    let y = 1.12 + (i / 4) as f32 * 0.26;
                    let half = f.half(0.148, 0.12, 0.07);
                    self.b.cube(Surface::CarPaint, 0.40, f.at(x, y, 0.07), half);
                    let half = f.half(0.10, 0.010, 0.002);
                    self.b.cube(steel, 0.05, f.at(x, y + 0.055, 0.142), half);
                    if i == 6 {
                        for k in 0..4 {
                            let k = k as f32;
                            let lean = f.turn() * Quat::from_rotation_z(-0.3 + 0.2 * k);
                            let c = f.at(x - 0.05 + 0.03 * k, y + 0.09, 0.155);
                            let half = Vec3::new(0.05, 0.075, 0.003);
                            self.glyph(Surface::Sign, Glyph::Squiggles, 0.72, c, half, lean);
                            self.paper_tone();
                        }
                    } else {
                        let at = y - 0.045;
                        self.sign(f, x, at, 0.142, Glyph::Squiggles, 0.05, 0.028, 0.7);
                        self.paper_tone();
                    }
                }
            }
            13 => {
                // A child's gallery, hung at a child's height.
                for i in 0..6 {
                    let x = s - 0.42 + (i % 3) as f32 * 0.40 + self.b.range(-0.03, 0.03);
                    let y = 1.02 + (i / 3) as f32 * 0.36 + self.b.range(-0.04, 0.04);
                    let lean = f.turn() * Quat::from_rotation_z(self.b.range(-0.10, 0.10));
                    let c = f.at(x, y, 0.010 + 0.001 * i as f32);
                    let half = Vec3::new(0.16, 0.12, 0.003);
                    self.glyph(Surface::Sign, Glyph::Family, 0.72, c, half, lean);
                }
            }
            14 => {
                // Mirror over a row of shoes: big, big, small.
                let half = f.half(0.24, 0.40, 0.016);
                self.b
                    .cube(Surface::Timber, 0.30, f.at(s, 1.55, 0.018), half);
                let half = f.half(0.20, 0.36, 0.010);
                self.b.cube(Surface::Pane, 1.4, f.at(s, 1.55, 0.030), half);
                for (i, (long, tone)) in [(0.14, 0.12), (0.12, 0.22), (0.075, 0.46)]
                    .into_iter()
                    .enumerate()
                {
                    for k in [-0.055, 0.055] {
                        let x = s - 0.34 + i as f32 * 0.32 + k;
                        let turn = f.turn() * Quat::from_rotation_y(self.b.range(-0.15, 0.15));
                        for (y, d, half) in [
                            (0.035, 0.05 + long, Vec3::new(0.040, 0.035, long)),
                            (
                                0.10,
                                0.045 + long * 0.5,
                                Vec3::new(0.038, 0.05, long * 0.45),
                            ),
                        ] {
                            let c = f.at(x, y, d);
                            self.b.put(Shape::Cube, Surface::Cloth, tone, c, half, turn);
                        }
                    }
                }
            }
            15 => {
                // Mop, broom, bucket of grey water.
                for (x, head) in [(-0.18, 0.75), (0.10, 0.24)] {
                    let (a, b) = (f.at(s + x, 0.10, 0.20), f.at(s + x + 0.05, 1.45, 0.03));
                    self.b.bar(Surface::Timber, 0.42, a, b, 0.013);
                    let half = f.half(0.12, 0.07, 0.035);
                    self.b
                        .cube(Surface::Cloth, head, f.at(s + x, 0.08, 0.20), half);
                }
                let c = f.at(s + 0.42, 0.14, 0.18);
                self.round(steel, 0.40, c, 0.13, 0.14);
                self.round(Surface::Pane, 0.5, c + Vec3::Y * 0.135, 0.115, 0.008);
            }
            16 => {
                // Fuse board, cables, and the arrow to the way out.
                let half = f.half(0.26, 0.34, 0.07);
                self.b.cube(steel, 0.36, f.at(s, 1.5, 0.07), half);
                self.sign(f, s, 1.62, 0.145, Glyph::Danger, 0.09, 0.08, 0.62);
                for i in 0..5 {
                    let x = s - 0.16 + i as f32 * 0.08;
                    let (a, b) = (f.at(x, 1.84, 0.05), f.at(x, top - 0.02, 0.05));
                    self.b.bar(Surface::Cloth, 0.10, a, b, 0.009);
                    let half = f.half(0.018, 0.035, 0.008);
                    self.b.cube(steel, 0.10, f.at(x, 1.40, 0.145), half);
                }
                self.arrow(f, s + 0.56, 1.75, 0.13, true);
            }
            17 => {
                // The family wall. Drawn without faces; one frame hangs empty.
                for (i, (x, y, hw, hh)) in [
                    (-0.40, 1.80, 0.15, 0.19),
                    (0.0, 1.88, 0.18, 0.13),
                    (0.38, 1.76, 0.13, 0.17),
                    (-0.36, 1.38, 0.12, 0.15),
                    (0.02, 1.50, 0.16, 0.20),
                    (0.40, 1.36, 0.17, 0.12),
                ]
                .into_iter()
                .enumerate()
                {
                    let half = f.half(hw + 0.022, hh + 0.022, 0.012);
                    self.b
                        .cube(Surface::Timber, 0.20, f.at(s + x, y, 0.012), half);
                    match i {
                        3 => {
                            let half = f.half(hw, hh, 0.003);
                            self.b
                                .cube(Surface::Plain, 0.60, f.at(s + x, y, 0.026), half);
                        }
                        1 | 5 => self.sign(f, s + x, y, 0.026, Glyph::Picture, hw, hh, 0.66),
                        _ => self.sign(f, s + x, y, 0.026, Glyph::Portrait, hw, hh, 0.66),
                    }
                }
            }
            18 => {
                // Towels and aprons on hooks.
                let half = f.half(0.52, 0.035, 0.016);
                self.b
                    .cube(Surface::Timber, 0.30, f.at(s, 1.62, 0.018), half);
                for i in 0..4 {
                    let x = s - 0.38 + i as f32 * 0.25;
                    let (a, b) = (f.at(x, 1.61, 0.02), f.at(x, 1.63, 0.08));
                    self.b.bar(steel, 0.5, a, b, 0.007);
                    let long = self.b.range(0.20, 0.42);
                    let tone = self.b.range(0.40, 0.80);
                    let half = Vec3::new(0.095, long, 0.018);
                    let c = f.at(x, 1.62 - long, 0.065);
                    self.b
                        .put(Shape::Cube, Surface::Hanging, tone, c, half, f.turn());
                }
            }
            19 => {
                // Flour sacks leaning on the wall, and the list of who owes for them.
                for (x, y, r) in [(-0.38, 0.0, 0.0), (0.02, 0.0, 0.1), (-0.18, 0.40, -0.1)] {
                    let rot = f.turn() * Quat::from_rotation_z(r);
                    let half = Vec3::new(0.20, 0.20, 0.12);
                    let c = f.at(s + x, y + 0.20, 0.14);
                    self.b
                        .put(Shape::Cube, Surface::Sandbag, 0.50, c, half, rot);
                }
                self.sign(f, s + 0.42, 1.45, 0.012, Glyph::Squiggles, 0.17, 0.24, 0.4);
            }
            20 => {
                // A growing child, measured on the wall. The marks stop two years ago.
                let half = f.half(0.055, 0.62, 0.008);
                self.b
                    .cube(Surface::Timber, 0.46, f.at(s, 1.0, 0.010), half);
                for (i, y) in [0.62, 0.74, 0.85, 0.95, 1.04, 1.11].into_iter().enumerate() {
                    let half = f.half(0.035, 0.004, 0.003);
                    self.b
                        .cube(Surface::Cloth, 0.06, f.at(s - 0.01, y, 0.020), half);
                    if i % 2 == 1 {
                        self.sign(f, s + 0.14, y, 0.008, Glyph::Squiggles, 0.06, 0.028, 0.66);
                        self.paper_tone();
                    }
                }
                self.sign(f, s, 1.78, 0.012, Glyph::Picture, 0.17, 0.13, 0.66);
            }
            21 => {
                // Old damage under plates, painted over twice.
                self.mark(f, s - 0.08, 1.35, Glyph::Claws, 0.50, 0.55, 0.2);
                for (x, y, hw, hh) in [(0.10, 1.30, 0.34, 0.26), (-0.12, 1.66, 0.22, 0.14)] {
                    let half = f.half(hw, hh, 0.010);
                    self.b.cube(steel, 0.38, f.at(s + x, y, 0.014), half);
                    self.bolts(f, s + x, y, hw, hh);
                }
            }
            23 => {
                // Posters over a bed: bands, a map of the tram lines, a kite plan.
                for (i, (x, y, hw, hh, g)) in [
                    (-0.36, 1.72, 0.20, 0.28, Glyph::Portrait),
                    (0.12, 1.84, 0.24, 0.16, Glyph::Picture),
                    (0.16, 1.44, 0.17, 0.22, Glyph::Squiggles),
                    (-0.34, 1.20, 0.14, 0.18, Glyph::Bus),
                    (0.50, 1.62, 0.12, 0.17, Glyph::Family),
                ]
                .into_iter()
                .enumerate()
                {
                    let lean = f.turn() * Quat::from_rotation_z(self.b.range(-0.07, 0.07));
                    let c = f.at(s + x, y, 0.008 + 0.002 * i as f32);
                    self.glyph(Surface::Sign, g, 0.62, c, Vec3::new(hw, hh, 0.003), lean);
                    if matches!(g, Glyph::Squiggles) {
                        self.paper_tone();
                    }
                }
            }
            24 => {
                // Board with the outline of every tool. One is missing: lent, not returned.
                let half = f.half(0.66, 0.42, 0.012);
                self.b
                    .cube(Surface::Timber, 0.46, f.at(s, 1.60, 0.014), half);
                for i in 0..8 {
                    let x = s - 0.54 + i as f32 * 0.154;
                    let long = [0.17, 0.13, 0.20, 0.11, 0.16, 0.19, 0.12, 0.15][i];
                    if i == 4 {
                        let half = f.half(0.030, long, 0.001);
                        self.b
                            .cube(Surface::Plain, 0.14, f.at(x, 1.66, 0.027), half);
                        continue;
                    }
                    let grip = f.half(0.016, long * 0.45, 0.014);
                    let y = 1.66 - long * 0.55;
                    self.b.cube(Surface::Timber, 0.20, f.at(x, y, 0.045), grip);
                    let rod = f.half(0.007, long * 0.55, 0.007);
                    self.b
                        .cube(steel, 0.66, f.at(x, 1.66 + long * 0.35, 0.045), rod);
                    let head = f.half(0.020 + 0.022 * (i % 3) as f32, 0.018, 0.014);
                    self.b
                        .cube(steel, 0.50, f.at(x, 1.66 + long * 0.9, 0.045), head);
                }
                let half = f.half(0.60, 0.014, 0.07);
                self.b
                    .cube(Surface::Timber, 0.34, f.at(s, 1.20, 0.075), half);
                for i in 0..6 {
                    let c = f.at(s - 0.46 + i as f32 * 0.18, 1.255, 0.075);
                    let tone = self.b.range(0.2, 0.7);
                    self.round(Surface::China, tone, c, 0.034, 0.042);
                }
            }
            25 => {
                // Three shelves of books, a radio with its back off on the lowest.
                for k in 0..3 {
                    let y = 1.18 + 0.36 * k as f32;
                    let half = f.half(0.62, 0.013, 0.11);
                    self.b.cube(Surface::Timber, 0.34, f.at(s, y, 0.11), half);
                    let mut x = if k == 0 { -0.06 } else { -0.56 };
                    while x < 0.54 {
                        let (t, h) = (self.b.range(0.011, 0.024), self.b.range(0.085, 0.14));
                        let tone = self.b.range(0.10, 0.66);
                        let c = f.at(s + x, y + 0.013 + h, 0.10);
                        self.b.cube(Surface::Cloth, tone, c, f.half(t, h, 0.08));
                        x += t * 2.0 + if self.b.chance(0.12) { 0.13 } else { 0.004 };
                    }
                }
                let c = f.at(s - 0.36, 1.29, 0.11);
                self.b
                    .cube(Surface::Timber, 0.24, c, f.half(0.16, 0.10, 0.08));
                for (x, tone, r) in [(-0.43, 0.5, 0.05), (-0.29, 0.8, 0.02)] {
                    let rot = Quat::from_rotation_arc(Vec3::Y, f.out);
                    let half = Vec3::new(r, 0.006, r);
                    let c = f.at(s + x, 1.29, 0.195);
                    self.b.put(Shape::Cylinder, steel, tone, c, half, rot);
                }
            }
            26 => {
                // Clocks that all stopped at the same minute.
                for (x, y, r, a) in [
                    (-0.30, 1.72, 0.17, 0.0),
                    (0.12, 1.90, 0.10, 0.0),
                    (0.34, 1.56, 0.13, 0.0),
                    (-0.02, 1.42, 0.08, 0.0),
                ] {
                    let rot = Quat::from_rotation_arc(Vec3::Y, f.out);
                    for (tone, r, d) in [(0.16, r, 0.020), (0.82, r * 0.86, 0.026)] {
                        let half = Vec3::new(r, 0.02, r);
                        let c = f.at(s + x, y, d);
                        self.b
                            .put(Shape::Cylinder, Surface::China, tone, c, half, rot);
                    }
                    for (turn, long) in [(0.7f32 + a, 0.42), (2.75, 0.62)] {
                        let c = f.at(s + x, y, 0.049);
                        let tip = f.at(
                            s + x + turn.sin() * r * long,
                            y + turn.cos() * r * long,
                            0.049,
                        );
                        self.b.bar(steel, 0.05, c, tip, 0.005);
                    }
                }
            }
            27 => {
                // Painted plates, and the gap where one fell.
                for (i, (x, y)) in [
                    (-0.4, 1.8),
                    (0.0, 1.8),
                    (0.4, 1.8),
                    (-0.2, 1.45),
                    (0.2, 1.45),
                ]
                .into_iter()
                .enumerate()
                {
                    let rot = Quat::from_rotation_arc(Vec3::Y, f.out);
                    if i == 3 {
                        let half = f.half(0.004, 0.012, 0.012);
                        self.b.cube(steel, 0.2, f.at(s + x, y + 0.1, 0.01), half);
                        continue;
                    }
                    for (tone, r, d) in [
                        (0.84, 0.14, 0.012),
                        (0.42, 0.105, 0.016),
                        (0.80, 0.085, 0.020),
                    ] {
                        let half = Vec3::new(r, 0.008, r);
                        let c = f.at(s + x, y, d);
                        self.b
                            .put(Shape::Cylinder, Surface::China, tone, c, half, rot);
                    }
                }
            }
            28 => {
                // Rolls of cloth on pegs, paper patterns pinned beside them.
                for i in 0..4 {
                    let y = 1.05 + 0.27 * i as f32;
                    let tone = [0.30, 0.66, 0.46, 0.80][i];
                    let (a, b) = (f.at(s - 0.62, y, 0.11), f.at(s + 0.12, y, 0.11));
                    self.tube(Surface::Cloth, tone, a, b, 0.075);
                    let c = f.at(s - 0.3, y - 0.14, 0.18);
                    let half = Vec3::new(0.20, 0.13, 0.006);
                    self.b
                        .put(Shape::Cube, Surface::Hanging, tone, c, half, f.turn());
                }
                for (x, y) in [(0.42, 1.75), (0.52, 1.35)] {
                    let c = f.at(s + x, y, 0.010);
                    let lean = f.turn() * Quat::from_rotation_z(self.b.range(-0.3, 0.3));
                    self.b.put(
                        Shape::Cube,
                        Surface::Plain,
                        0.70,
                        c,
                        Vec3::new(0.13, 0.19, 0.003),
                        lean,
                    );
                }
            }
            _ => {
                // Calendar with every quiet day crossed out, and shopping lists.
                self.sign(f, s, 1.62, 0.010, Glyph::Tally, 0.21, 0.15, 0.68);
                self.sign(f, s, 1.92, 0.010, Glyph::Picture, 0.21, 0.14, 0.62);
                for (x, y) in [(0.38, 1.70), (0.36, 1.42)] {
                    self.sign(f, s + x, y, 0.010, Glyph::Squiggles, 0.08, 0.11, 0.7);
                    self.paper_tone();
                }
            }
        }
    }
}
