//! Everyday life and panic: what bodies, faces and hands do for every [`Activity`], and how
//! people who share one mesh are told apart.

use super::*;

/// Something a character can hold for a while. The mesh has a `held_*` part for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Cup,
    Phone,
    Broom,
    Paper,
    Bag,
    Tray,
    Rag,
    Gun,
    OilCan,
    Match,
    Fuse,
    Key,
}

impl Item {
    fn of(part: &str) -> Option<Self> {
        let name = part.strip_prefix("held_")?;
        [
            ("cup", Item::Cup),
            ("phone", Item::Phone),
            ("broom", Item::Broom),
            ("paper", Item::Paper),
            ("bag", Item::Bag),
            ("tray", Item::Tray),
            ("rag", Item::Rag),
            ("gun", Item::Gun),
            ("oil", Item::OilCan),
            ("match", Item::Match),
            ("fuse", Item::Fuse),
            ("key", Item::Key),
        ]
        .into_iter()
        .find_map(|(start, item)| name.starts_with(start).then_some(item))
    }
}

/// What makes this one person different from others with the same mesh. Depends on the entity only.
#[derive(Clone, Debug, Default)]
pub(super) struct Looks {
    pub height: f32,
    /// Brightness of every part relative to the mesh. Greys stay grey.
    pub tones: Vec<f32>,
    /// Parts this person never shows.
    hidden: Vec<bool>,
    items: Vec<Option<Item>>,
}

fn text_hash(text: &str) -> u32 {
    text.bytes().fold(0x811C_9DC5, |h, c| (h ^ c as u32).wrapping_mul(0x0100_0193))
}

impl Looks {
    pub fn new(rig: &CharacterRig, kind: Kind, seed: u32) -> Self {
        let names = &rig.submesh_names;
        let alts = names
            .iter()
            .filter_map(|n| n.strip_prefix("alt")?.split('_').next()?.parse::<u32>().ok())
            .max()
            .map_or(1, |n| n + 1);
        let pick = ((hash(3, seed) * alts as f32) as u32).min(alts - 1);
        let varied = kind.is_crowd();
        let tone = |name: &str| {
            if !varied || name.starts_with("held_") {
                return 1.0;
            }
            // Parts of one garment share the name, so they change together.
            let r = hash(text_hash(name) as i64, seed);
            match name {
                n if n.contains("stitch") || n.contains("thread") => 1.0,
                "skin" | "lid" => 0.86 + 0.24 * hash(11, seed),
                "eye_white" | "iris" | "shade" | "reflective" | "bells" | "buttons" | "gear" | "gun_steel" => 1.0,
                n if n.contains("hair") => 0.70 + 0.95 * r * r,
                _ => 0.66 + 0.74 * r,
            }
        };
        Self {
            height: if varied { 0.945 + 0.105 * hash(7, seed) } else { 1.0 },
            tones: names.iter().map(|n| tone(n)).collect(),
            hidden: names
                .iter()
                .map(|n| {
                    if let Some(rest) = n.strip_prefix("alt") {
                        rest.split('_').next().and_then(|k| k.parse::<u32>().ok()) != Some(pick)
                    } else {
                        n.starts_with("opt_") && hash(text_hash(n) as i64, seed ^ 0x51) > 0.42
                    }
                })
                .collect(),
            items: names.iter().map(|n| Item::of(n)).collect(),
        }
    }

    /// 1 or more when nobody would take one for the other.
    pub fn difference(&self, other: &Looks, rig: &CharacterRig) -> f32 {
        let mut garments: Vec<(&str, f32)> = Vec::new();
        let mut shape = false;
        for (i, name) in rig.submesh_names.iter().enumerate() {
            if self.items[i].is_some() {
                continue;
            }
            shape |= self.hidden[i] != other.hidden[i];
            if !self.hidden[i] && !garments.iter().any(|(n, _)| n == name) {
                garments.push((name, (self.tones[i] - other.tones[i]).abs()));
            }
        }
        garments.sort_by(|a, b| b.1.total_cmp(&a.1));
        // Two pieces of clothing in another tone count as much as another haircut.
        let tones: f32 = garments.iter().take(2).map(|g| g.1).sum();
        tones * 0.8 + if shape { 0.55 } else { 0.0 } + (self.height - other.height).abs() * 2.0
    }

    pub fn shows(&self, part: usize, holding: [Option<Item>; 2]) -> bool {
        match self.items[part] {
            Some(item) => holding.contains(&Some(item)),
            None => !self.hidden[part],
        }
    }

    fn has(&self, item: Item) -> bool {
        self.items.contains(&Some(item))
    }
}

/// Which individual an entity is.
#[derive(Clone, Debug)]
pub(super) struct Role {
    pub seed: u32,
    mesh: String,
}

/// People closer than this to each other are compared side by side.
const SIDE_BY_SIDE: f32 = 14.0;

/// Gives every person a look of their own. The name decides, so somebody met again elsewhere
/// (`stuck_van`, later `helped_van`) is recognised. Strangers with one mesh who stand near each
/// other get looks that differ clearly.
pub(super) fn hand_out_looks(world: &World, cast: &mut BTreeMap<EntityId, Role>) {
    let mesh_of = |id: &EntityId| world.mesh_assets.get(id).map(|m| m.0.as_str());
    cast.retain(|id, r| world.npcs.contains_key(id) && mesh_of(id) == Some(r.mesh.as_str()));
    if cast.len() == world.npcs.len() {
        return;
    }
    let known = |id: &EntityId| world.names.get(id).and_then(|n| {
        n.0.strip_prefix("stuck_").or(n.0.strip_prefix("helped_")).map(str::to_owned)
    });
    let mut taken: Vec<(EntityId, Looks)> = Vec::new();
    for (id, r) in cast.iter() {
        if let Some(rig) = character_rig(&r.mesh) {
            taken.push((*id, Looks::new(rig, Kind::of(&r.mesh), r.seed)));
        }
    }
    // Those who must be recognised choose first.
    let mut ids: Vec<_> = world.npcs.keys().filter(|id| !cast.contains_key(id)).copied().collect();
    ids.sort_by_key(|id| (known(id).is_none(), *id));
    for id in ids {
        let Some(mesh) = mesh_of(&id) else { continue };
        let Some(rig) = character_rig(mesh) else { continue };
        let kind = Kind::of(mesh);
        let fixed = known(&id);
        let own = match (&fixed, world.names.get(&id)) {
            (Some(name), _) => text_hash(name),
            (None, Some(n)) => text_hash(&n.0),
            (None, None) => id.index,
        };
        let at = world.transforms.get(&id).map_or(Vec3::ZERO, |t| t.position);
        let mut best = (f32::MIN, own, Looks::new(rig, kind, own));
        if fixed.is_none() && kind.is_crowd() {
            for k in 0..24_u32 {
                let seed = own.wrapping_add(k.wrapping_mul(0x9E37_79B9));
                let looks = Looks::new(rig, kind, seed);
                let apart = taken
                    .iter()
                    .filter(|(o, l)| mesh_of(o) == Some(mesh) && l.tones.len() == looks.tones.len())
                    .map(|(o, l)| {
                        let far = world.transforms.get(o).map_or(f32::MAX, |t| t.position.distance(at));
                        looks.difference(l, rig) * if far < SIDE_BY_SIDE { 1.0 } else { 4.0 }
                    })
                    .fold(f32::MAX, f32::min);
                if apart > best.0 {
                    best = (apart, seed, looks);
                }
                if apart >= 1.0 {
                    break;
                }
            }
        }
        cast.insert(id, Role { seed: best.1, mesh: mesh.to_owned() });
        taken.push((id, best.2));
    }
}

pub(super) const ACTS: usize = 12;

pub(super) fn is_seat(a: Activity) -> bool {
    matches!(a, Activity::Sit | Activity::SitDrink | Activity::SitTalk)
}

fn is_talk(a: Activity) -> bool {
    matches!(a, Activity::SitTalk | Activity::Chat)
}

/// Somebody who can be talked to.
#[derive(Clone, Copy)]
pub(super) struct Folk {
    pub id: EntityId,
    pub at: Vec3,
    pub facing: Vec3,
    pub act: Activity,
    pub speaks: bool,
}

/// Distance at which people belong to one conversation.
const EARSHOT: f32 = 2.6;

impl Folk {
    /// Others close by and not behind the back.
    fn company<'a>(&'a self, all: &'a [Folk]) -> impl Iterator<Item = (&'a Folk, f32)> {
        all.iter().filter_map(move |o| {
            let d = o.at - self.at;
            let far = d.length();
            let sociable = is_seat(o.act) || matches!(o.act, Activity::Chat | Activity::Serve | Activity::Free);
            (o.id != self.id && far < EARSHOT && sociable && d.dot(self.facing) > -0.25 * far).then_some((o, far))
        })
    }
}

/// Decides who has the word. People take turns; the choice depends on time and entities only.
pub(super) fn hold_conversations(folks: &mut [Folk], time: f64) {
    let speaks: Vec<bool> = folks
        .iter()
        .map(|f| {
            if !is_talk(f.act) {
                return false;
            }
            let partner = f.company(folks).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(o, _)| *o);
            let key = partner.map_or(f.id.index, |o| o.id.index.min(f.id.index));
            let slot = (time / 3.4 + hash(21, key) as f64).floor() as i64;
            let word = hash(slot, key);
            match partner {
                Some(o) if is_talk(o.act) => (word < 0.5) == (f.id.index < o.id.index),
                _ => word < 0.62,
            }
        })
        .collect();
    for (f, s) in folks.iter_mut().zip(speaks) {
        f.speaks = s;
    }
}

/// Whoever `me` should look at: the nearest speaker, else the nearest partner in a talk.
pub(super) fn listens_to(me: &Folk, all: &[Folk]) -> Option<Vec3> {
    if !(is_seat(me.act) || matches!(me.act, Activity::Chat | Activity::Serve)) {
        return None;
    }
    me.company(all)
        .filter(|(o, _)| o.speaks || is_talk(me.act))
        .min_by(|a, b| b.0.speaks.cmp(&a.0.speaks).then(a.1.total_cmp(&b.1)))
        .map(|(o, _)| o.at + Vec3::Y * if is_seat(o.act) { 1.2 } else { 1.6 })
}

/// Direction ahead with only the wrist's roll added, for things turned in a lock.
fn m_rot(hand: Mat4, face: Quat) -> Quat {
    let up = face.inverse() * hand.transform_vector3(Vec3::X);
    face * Quat::from_rotation_z(up.y.atan2(up.x))
}

impl Actor {
    pub(super) fn w(&self, a: Activity) -> f32 {
        self.acts[a as usize]
    }

    /// Takes note of a new activity, also while the body is out of sight.
    pub(super) fn note(&mut self, act: Activity) {
        if act == self.act {
            return;
        }
        self.act = act;
        match act {
            Activity::Stare => {
                // Nobody gets up at once: whoever sat keeps sitting and stares.
                self.since_shock = 0.0;
                self.flinch.v -= 5.0;
            }
            Activity::Panic if self.since_shock > 3.0 => self.since_shock = 0.0,
            Activity::Cower => {}
            _ => self.since_shock = self.since_shock.max(3.0),
        }
        if act != Activity::Stare {
            self.seat = is_seat(act);
        }
        self.pick_items();
    }

    /// Chooses what is in the hands.
    pub(super) fn pick_items(&mut self) {
        let has = |i: Item| Some(i).filter(|i| self.looks.has(*i));
        let whim = hash(31, self.seed);
        let [left, right] = &mut self.holding;
        match self.act {
            // Frozen with whatever they had.
            Activity::Stare => {}
            Activity::SitDrink => (*left, *right) = (None, has(Item::Cup)),
            Activity::Sit => {
                (*left, *right) = (None, None);
                let reads = matches!(self.kind, Kind::OldMan | Kind::Jogger | Kind::TramDriver) || whim < 0.38;
                if reads && self.kind != Kind::Hero {
                    *left = has(Item::Paper);
                } else if whim < 0.72 && self.kind != Kind::Hero {
                    *right = has(Item::Phone);
                }
            }
            Activity::Serve => (*left, *right) = (None, has(Item::Tray).or(has(Item::Rag))),
            Activity::Sweep => (*left, *right) = (None, has(Item::Broom)),
            Activity::Fight => (*left, *right) = (None, has(Item::Gun).or(has(Item::Broom))),
            Activity::Free | Activity::Chat => {
                (*left, *right) = (None, None);
                let shops = matches!(self.kind, Kind::MarketWoman | Kind::Mother);
                if shops || (self.kind.is_crowd() && !matches!(self.kind, Kind::Guard | Kind::Builder | Kind::Waitress | Kind::Waiter) && whim > 0.78) {
                    *left = has(Item::Bag);
                }
                if self.act == Activity::Free && self.kind == Kind::Waitress {
                    *right = has(Item::Tray);
                } else if self.act == Activity::Free && matches!(self.kind, Kind::Citizen | Kind::Mother | Kind::Regular) && whim < 0.24 {
                    *right = has(Item::Phone);
                }
            }
            _ => (*left, *right) = (None, None),
        }
        // Without a mesh for it, hands stay empty.
    }

    /// Moves the weights of all activities, sitting and falling.
    pub(super) fn settle_acts(&mut self, s: &Sense, dt: f32) {
        // Getting up from a cower takes a moment, unless it is to run.
        let hurry = matches!(self.act, Activity::Cower | Activity::Panic | Activity::Fight | Activity::Down);
        let tau = if hurry { 0.16 } else { 0.16 + 0.22 * self.w(Activity::Cower) };
        for (i, w) in self.acts.iter_mut().enumerate() {
            let on = if i == self.act as usize { 1.0 } else { 0.0 };
            approach(w, on, tau, dt);
        }
        // Sitting down and standing up take the same time from any frame rate.
        let step = dt / 0.95;
        self.seated = if self.seat { (self.seated + step).min(1.0) } else { (self.seated - step * 1.25).max(0.0) };
        self.fallen = if self.act == Activity::Down {
            self.fallen + dt
        } else {
            (self.fallen.min(1.15) - dt * 0.85).max(0.0)
        };
        approach(&mut self.speaking, if s.speaks { 1.0 } else { 0.0 }, 0.22, dt);
        approach(&mut self.burning, if s.burning() { 1.0 } else { 0.0 }, 0.12, dt);
        // Eyes jump ahead of the head, then the head catches up and they return to the middle.
        for i in 0..2 {
            let lead = ((self.aim[i] - self.look[i]) * [1.6, 1.8][i]).clamp(-1.0, 1.0);
            approach(&mut self.gaze[i], lead, 0.035, dt);
        }
    }

    /// Adds every activity but `Free` on top of the free pose, then the chair and the floor.
    pub(super) fn act_out(&self, s: &Sense, free: Pose, walk: f32) -> Pose {
        let mut p = free.clone();
        let mut total = self.w(Activity::Free);
        type Act = fn(&Actor, &Sense, &mut Pose, f32);
        let table: [(Activity, Act); 10] = [
            (Activity::Sit, Self::act_sit),
            (Activity::SitDrink, Self::act_drink),
            (Activity::SitTalk, Self::act_sit_talk),
            (Activity::Serve, Self::act_serve),
            (Activity::Chat, Self::act_chat),
            (Activity::Sweep, Self::act_sweep),
            (Activity::Stare, Self::act_stare),
            (Activity::Panic, Self::act_panic),
            (Activity::Cower, Self::act_cower),
            (Activity::Fight, Self::act_fight),
        ];
        for (act, play) in table {
            let w = self.w(act);
            if w < 0.003 {
                continue;
            }
            let mut q = free.clone();
            play(self, s, &mut q, walk);
            total += w;
            p.blend(&q, w / total);
        }
        if self.seated > 0.0 {
            self.take_seat(s, &mut p);
        }
        if self.fallen > 0.0 {
            self.pose_fall(&mut p, self.fallen);
        }
        p
    }

    /// Bends the legs over a chair 0.45 m high that stands on the entity's origin.
    fn take_seat(&self, s: &Sense, p: &mut Pose) {
        let u = self.seated;
        let down = smooth(0.0, 1.0, u);
        let hip = p.piv(b::THIGH[0]);
        let (thigh, shin) = (
            hip.distance(p.piv(b::SHIN[0])),
            p.piv(b::SHIN[0]).distance(p.piv(b::FOOT[0])),
        );
        let ankle = p.piv(b::FOOT[0]).y;
        let seat = self.above(s, 0.45) + 0.085;
        p.shift = p.shift.lerp(Vec3::new(p.shift.x * 0.3, seat - hip.y, -0.02), down);
        p.hips = p.hips.slerp(Quat::IDENTITY, down);
        // Weight goes over the feet half way.
        p.bend_torso(0.55 * (PI * u).sin().powi(2), 0.0, 0.0);
        let restless = self.now_and_then(9.0, 0.30, 61);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            // One foot steps forward after the other.
            let e = smooth(0.12 * i as f32, 0.70 + 0.12 * i as f32, u);
            let hang = (seat - shin - ankle).max(0.0);
            let swing = if hang > 0.05 { 0.07 * (self.clock * 4.2 + i as f64 * PI as f64).sin() as f32 } else { 0.0 };
            let tuck = [0.02, -0.07][(self.seed as usize + i) % 2] - 0.10 * restless * i as f32;
            let foot = &mut p.feet[i];
            foot.at = foot.at.lerp(Vec3::new(sd * hip.x.abs() * 1.35, 0.0, thigh * 0.96 + tuck + swing), e);
            foot.lift = mix(foot.lift, hang, e) + 0.05 * (PI * e).sin();
            foot.pitch = mix(foot.pitch, 0.10 * restless * i as f32 + hang.min(0.5) * 0.4, e);
            foot.yaw = mix(foot.yaw, sd * 0.16, e);
        }
        p.seated = down;
        p.planted = p.planted.filter(|_| u < 0.3);
        p.parked = true;
    }

    /// Height in body units of furniture `h` metres above the entity's own floor.
    fn above(&self, s: &Sense, h: f32) -> f32 {
        h / s.size - self.footing
    }

    /// Height of the table top (0.75 m) in the frame of a seated torso.
    fn table(&self, s: &Sense, p: &Pose) -> f32 {
        let hip = p.piv(b::THIGH[0]).y;
        self.above(s, 0.75) - (self.above(s, 0.45) + 0.085 - hip)
    }

    /// Upright, at ease, looking at whoever speaks.
    fn upright(&self, p: &mut Pose, lean: f32) {
        let breath = (self.clock * 1.4).sin() as f32;
        let nod = self.now_and_then(4.3, 0.22, 62) * (1.0 - self.speaking) * self.attention;
        p.torso = p.hips.inverse() * p.hips;
        p.neck = Quat::IDENTITY;
        p.head = Quat::IDENTITY;
        p.bend_torso(lean + 0.012 * breath + self.flinch.x * 0.4, 0.30 * self.look[0] + 0.04 * self.drift(0.23, 3.0), 0.03 * self.drift(0.3, 2.0));
        p.look(
            self.look[0] * 0.72 + 0.22 * (1.0 - self.attention) * self.drift(0.31, 4.0),
            self.look[1] - lean * 0.7 + 0.05 * self.drift(0.37, 5.0) + 0.16 * nod * (self.clock * 9.0).sin() as f32,
            0.07 * self.drift(0.27, 6.0) + 0.05 * self.speaking * (self.clock * 2.9).sin() as f32,
        );
    }

    /// Hands that underline words. `rest` is where they come from.
    fn gesture(&self, p: &mut Pose, rest: [Vec3; 2], weight: f32) {
        let t = self.clock * (0.85 + 0.3 * hash(41, self.seed) as f64);
        let (a, z) = ((t * 5.3).sin() as f32, (t * 3.1 + 1.0).sin() as f32);
        // Which hand leads changes every few seconds.
        let lead = smooth(-0.4, 0.4, (t * 0.9).sin() as f32);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let k = weight * [mix(0.25, 1.0, lead), mix(1.0, 0.25, lead)][i];
            let up = Vec3::new(sd * (0.23 + 0.05 * z), 1.23 + 0.055 * a, 0.33 + 0.045 * z);
            p.hands[i] = rest[i].lerp(up, k);
            p.elbows[i] = Vec3::new(sd * 0.9, -0.5, -0.5);
            p.hand_turn[i] = Quat::from_rotation_y(-sd * 0.5 * k) * Quat::from_rotation_x(-0.35 * k * (1.0 + a) * 0.5);
        }
    }

    fn forearms_on_table(&self, s: &Sense, p: &Pose) -> [Vec3; 2] {
        let y = self.table(s, p) + 0.045;
        [Vec3::new(0.130, y, 0.335), Vec3::new(-0.150, y, 0.350)]
    }

    fn act_sit(&self, s: &Sense, p: &mut Pose, _walk: f32) {
        self.upright(p, 0.07);
        let rest = self.forearms_on_table(s, p);
        p.hands = rest;
        p.elbows = [Vec3::new(0.9, -0.3, -0.6), Vec3::new(-0.9, -0.3, -0.6)];
        if self.holding[0] == Some(Item::Paper) {
            let y = rest[0].y + 0.150;
            p.hands = [Vec3::new(0.235, y, 0.300), Vec3::new(-0.235, y, 0.300)];
            // Eyes follow the lines, and now and then a page is shaken flat.
            let flick = self.now_and_then(8.0, 0.10, 63) * (self.clock * 24.0).sin() as f32;
            p.hands[0].y += 0.018 * flick;
            p.hands[1].y -= 0.018 * flick;
            p.look(0.05 * (self.clock * 1.9).sin() as f32, 0.20, 0.0);
        } else if self.holding[1] == Some(Item::Phone) {
            p.hands[1] = Vec3::new(-0.060, rest[1].y + 0.115, 0.300);
            p.bend_torso(0.08, 0.0, 0.0);
            p.look(-0.05, 0.34, 0.0);
        } else {
            // A bite now and then.
            let bite = self.now_and_then(6.5, 0.36, 64);
            p.hands[1] = p.hands[1].lerp(p.at_face(Vec3::new(-0.035, 1.485, 0.190)), bite);
            p.elbows[1] = p.elbows[1].lerp(Vec3::new(-1.0, -0.6, 0.0), bite);
            p.hand_turn[1] = Quat::from_rotation_x(-0.5 * bite);
            p.look(0.0, 0.10 * bite, 0.0);
        }
    }

    fn act_drink(&self, s: &Sense, p: &mut Pose, _walk: f32) {
        self.upright(p, 0.06);
        let rest = self.forearms_on_table(s, p);
        p.hands = rest;
        p.elbows = [Vec3::new(0.9, -0.3, -0.6), Vec3::new(-0.9, -0.4, -0.5)];
        p.hands[1] = Vec3::new(-0.125, rest[1].y + 0.010, 0.350);
        let k = self.now_and_then(7.5, 0.44, 65);
        let sip = smooth(0.80, 1.0, k);
        p.hands[1] = p.hands[1].lerp(p.at_face(Vec3::new(-0.050, 1.475, 0.200)), smooth(0.0, 0.85, k));
        p.hands[1].y += 0.012 * sip;
        p.elbows[1] = p.elbows[1].lerp(Vec3::new(-1.0, -0.8, 0.1), k);
        p.look(-self.look[0] * 0.5 * k, 0.10 * k - 0.24 * sip, 0.0);
        p.sip = sip;
    }

    fn act_sit_talk(&self, s: &Sense, p: &mut Pose, _walk: f32) {
        self.upright(p, 0.05 + 0.08 * self.speaking);
        let rest = self.forearms_on_table(s, p);
        self.gesture(p, rest, 0.92 * self.speaking);
    }

    fn act_chat(&self, _s: &Sense, p: &mut Pose, walk: f32) {
        self.upright(p, 0.02);
        // Weight on one leg, changing sides.
        let side = self.drift(0.35, 2.0) * (1.0 - walk);
        p.shift.x += 0.030 * side;
        let hip = Vec3::new(-0.225, 1.030, 0.020);
        let hang = [p.hands[0], if hash(33, self.seed) < 0.45 { hip } else { p.hands[1] }];
        let keep = p.hands[0];
        self.gesture(p, hang, 0.95 * self.speaking);
        if hang[1] == hip {
            p.elbows[1] = p.elbows[1].lerp(Vec3::new(-1.0, 0.0, -0.4), 1.0 - self.speaking);
        }
        if self.holding[0] == Some(Item::Bag) {
            p.hands[0] = keep;
            p.hand_turn[0] = Quat::IDENTITY;
        }
        if self.kind == Kind::Hero {
            // The lantern and the blade stay down.
            p.hands = [p.hands[0].lerp(keep, 0.7), Vec3::new(-0.27, 0.93, 0.12)];
        }
    }

    fn act_serve(&self, s: &Sense, p: &mut Pose, walk: f32) {
        self.upright(p, 0.10 * (1.0 - walk));
        if self.holding[1] == Some(Item::Tray) {
            self.carry_tray(p);
            return;
        }
        let counter = self.above(s, 1.03);
        // Wipes in circles, then pours a cup with care.
        let pour = self.now_and_then(12.0, 0.42, 66);
        let t = self.clock * 3.4;
        let (a, z) = (t.sin() as f32, t.cos() as f32);
        p.hands[1] = Vec3::new(-0.13 + 0.115 * a, counter + 0.030, 0.390 + 0.055 * z);
        p.hands[0] = Vec3::new(0.235, counter + 0.025, 0.300);
        p.hands[0] = p.hands[0].lerp(Vec3::new(0.115, counter + 0.215, 0.355), pour);
        p.hands[1] = p.hands[1].lerp(Vec3::new(-0.060, counter + 0.060, 0.370), pour);
        p.hand_turn[0] = Quat::from_rotation_z(-0.7 * pour);
        p.elbows = [Vec3::new(1.0, -0.2, -0.5), Vec3::new(-1.0, -0.2, -0.5)];
        p.bend_torso(0.06, -0.05 * a * (1.0 - pour), 0.0);
        p.look(0.0, 0.30 * (1.0 - self.attention).max(0.6 * pour), 0.0);
    }

    /// Flat hand at the shoulder with a tray on it.
    pub(super) fn carry_tray(&self, p: &mut Pose) {
        p.hands[1] = Vec3::new(-0.270, 1.325 + 0.006 * (self.clock * 2.0).sin() as f32, 0.200);
        p.elbows[1] = Vec3::new(-0.5, -1.0, 0.1);
        p.hand_turn[1] = Quat::from_rotation_x(-1.1);
    }

    fn act_sweep(&self, _s: &Sense, p: &mut Pose, _walk: f32) {
        // Two short strokes and a longer one.
        let t = self.clock * 2.7;
        let stroke = (t.sin() + 0.25 * (t * 2.0).sin()) as f32;
        let up = Vec3::new(0.150 - 0.030 * stroke, 1.285, 0.225);
        let low = Vec3::new(-0.085 + 0.150 * stroke, 0.985, 0.330 + 0.030 * stroke.abs());
        p.torso = Quat::IDENTITY;
        p.neck = Quat::IDENTITY;
        p.head = Quat::IDENTITY;
        p.bend_torso(0.20 + 0.03 * stroke, 0.24 * stroke, 0.04 * stroke);
        p.shift.x += 0.025 * stroke;
        p.shift.y -= 0.025;
        p.hands = [up, low];
        p.elbows = [Vec3::new(1.0, 0.0, -0.3), Vec3::new(-1.0, 0.1, -0.5)];
        p.hand_turn = [Quat::IDENTITY; 2];
        let rest = self.now_and_then(13.0, 0.25, 67);
        p.look(0.5 * self.look[0] - 0.12 * stroke, 0.30 * (1.0 - rest), 0.0);
    }

    fn act_stare(&self, s: &Sense, p: &mut Pose, walk: f32) {
        // A jolt, then nothing moves but the breath.
        let t = self.since_shock;
        let jolt = keys(t, &[(0.0, 0.0), (0.10, 1.0), (0.35, 0.75), (1.4, 0.0)]);
        let breath = (self.clock * 3.2).sin() as f32;
        let up = self.look[1].min(0.0);
        p.torso = Quat::IDENTITY;
        p.neck = Quat::IDENTITY;
        p.head = Quat::IDENTITY;
        p.bend_torso(-0.05 - 0.14 * jolt + 0.012 * breath + 0.35 * up, 0.42 * self.look[0], 0.0);
        p.look(0.58 * self.look[0], 0.65 * self.look[1] - 0.03 + 0.12 * jolt, 0.03 * self.drift(0.4, 6.0));
        p.shift.y -= 0.03 * jolt;
        p.shift.z -= 0.045 * (1.0 - walk) * (1.0 - self.seated);
        if self.seated > 0.4 {
            // Grips the edge of the table; the cup is forgotten half way.
            let y = self.table(s, p) + 0.040;
            p.hands = [Vec3::new(0.215, y + 0.10 * jolt, 0.290), Vec3::new(-0.200, y + 0.13 * jolt, 0.300)];
            p.elbows = [Vec3::new(0.8, -0.4, -0.7), Vec3::new(-0.8, -0.4, -0.7)];
            return;
        }
        match hash(35, self.seed) {
            // One hand at the mouth, both half raised, or simply hanging.
            r if r < 0.34 && self.kind != Kind::Hero => {
                let k = smooth(0.4, 1.3, t);
                p.hands[0] = p.hands[0].lerp(p.at_face(Vec3::new(0.020, 1.455, 0.195)), k);
                p.elbows[0] = Vec3::new(1.0, -0.8, 0.1);
            }
            r if r < 0.62 && self.kind != Kind::Hero => {
                for i in 0..2 {
                    let sd = [1.0, -1.0][i];
                    p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.20, 1.19, 0.27), 0.85);
                    p.hand_turn[i] = Quat::from_rotation_x(-0.6);
                }
            }
            _ => {}
        }
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] += Vec3::new(sd * 0.03, 0.10, 0.10) * jolt;
        }
    }

    fn act_panic(&self, s: &Sense, p: &mut Pose, walk: f32) {
        let style = hash(37, self.seed);
        let speed = s.to_rig(self.velocity).z.max(0.0);
        let (sw, run) = (p.swing, walk * smooth(1.5, 3.5, speed));
        // Stumbles, glances back, and never runs quite straight.
        let glance = self.now_and_then(3.1 + 1.5 * style as f64, 0.28, 68);
        let side = if hash(38, self.seed) < 0.5 { 1.0 } else { -1.0 };
        p.torso = Quat::IDENTITY;
        p.neck = Quat::IDENTITY;
        p.head = Quat::IDENTITY;
        let wobble = self.drift(3.3, 7.0);
        p.bend_torso(0.13 + 0.25 * run, 0.24 * sw + 0.35 * side * glance, 0.09 * wobble);
        p.look(1.05 * side * glance + 0.2 * self.look[0] * (1.0 - run), -0.16 - 0.10 * run, 0.08 * wobble);
        p.shift.x += 0.030 * wobble * run;
        p.shift.y += 0.018 * run * (TAU * 2.0 * self.phase).sin() - 0.03 * (1.0 - run);
        // Arms: thrown up, held over the head, or pumping hard.
        let wave = (self.clock * 9.5).sin() as f32;
        let high = if style < 0.40 { self.now_and_then(2.3, 0.75, 69) } else if style < 0.68 { 0.9 } else { 0.0 };
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let beat = sw * sd;
            let pump = Vec3::new(sd * 0.215, 1.18 - 0.17 * beat, 0.14 - 0.25 * beat);
            let up = if style < 0.40 {
                Vec3::new(sd * (0.30 + 0.06 * wave), 1.80 + 0.08 * wave * sd, 0.20 - 0.10 * beat)
            } else {
                // Covers the head, elbows forward.
                Vec3::new(sd * 0.095, 1.735, 0.060)
            };
            p.hands[i] = pump.lerp(up, high);
            p.elbows[i] = Vec3::new(sd, -0.3, -0.7).lerp(Vec3::new(sd * 1.0, -0.2, 0.5), high);
            p.hand_turn[i] = Quat::from_rotation_x(0.2 - 0.7 * high * if style < 0.4 { 1.0 } else { 0.0 });
            // Knees come up higher than in a jog, heels fly.
            p.feet[i].lift *= 1.0 + 0.45 * run;
        }
        p.run = p.run.max(run);
    }

    fn act_cower(&self, _s: &Sense, p: &mut Pose, _walk: f32) {
        let shake = self.twitch(13.0, 70) * 0.012;
        let sob = (self.clock * 5.0).sin() as f32;
        p.shift = Vec3::new(0.0, -0.500 + 0.008 * sob, -0.09);
        p.hips = Quat::IDENTITY;
        p.torso = Quat::IDENTITY;
        p.neck = Quat::IDENTITY;
        p.head = Quat::IDENTITY;
        p.bend_torso(0.80 + 0.03 * sob, 0.06 * self.drift(0.5, 1.0), shake * 2.0);
        // Peeks out for a moment.
        let peek = self.now_and_then(6.0, 0.25, 71);
        p.look(0.4 * self.look[0] * peek, 0.42 - 0.75 * peek, 0.0);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] = Vec3::new(sd * 0.075 + shake, 1.715 - 0.02 * peek, 0.085);
            p.elbows[i] = Vec3::new(sd * 0.8, -0.5, 0.7);
            p.hand_turn[i] = Quat::from_rotation_z(sd * 0.5) * Quat::from_rotation_x(0.5);
            let foot = &mut p.feet[i];
            let rest = Vec3::new(sd * 0.115, 0.0, [0.16, -0.13][i]);
            *foot = Foot { at: rest, lift: 0.0, pitch: [0.0, 0.62][i], yaw: sd * 0.22 };
        }
    }

    fn act_fight(&self, _s: &Sense, p: &mut Pose, walk: f32) {
        let still = 1.0 - walk;
        p.torso = Quat::IDENTITY;
        p.neck = Quat::IDENTITY;
        p.head = Quat::IDENTITY;
        p.shift.y -= 0.075 * still;
        let turn = self.look[0].clamp(-1.0, 1.0);
        for i in 0..2 {
            p.feet[i].at.z += [0.17, -0.19][i] * still;
            p.feet[i].at.x *= 1.0 + 0.25 * still;
            p.feet[i].yaw += [0.0, -0.45][i] * still;
        }
        if self.holding[1] == Some(Item::Gun) {
            // Short bursts, a look over the sights in between.
            let cycle = (self.clock / 2.3 + hash(39, self.seed) as f64).fract() as f32 * 2.3;
            let shot = if cycle < 0.62 { (-(cycle % 0.155) * 26.0).exp() } else { 0.0 };
            let rest = smooth(0.8, 1.1, cycle) * (1.0 - smooth(1.7, 2.1, cycle));
            p.bend_torso(0.14 - 0.05 * shot, 0.55 * turn - 0.40, 0.0);
            let back = Vec3::new(0.0, 0.010, -0.030) * shot - Vec3::Y * 0.05 * rest;
            p.hands = [Vec3::new(0.135, 1.385, 0.545) + back, Vec3::new(-0.075, 1.365, 0.225) + back];
            p.elbows = [Vec3::new(0.7, -1.0, 0.0), Vec3::new(-1.0, -0.5, -0.1)];
            p.look(0.45 * turn + 0.34, 0.06 - 0.05 * rest, -0.14 * (1.0 - rest));
            return;
        }
        // Jabs with whatever there is.
        let cycle = (self.clock / 1.15 + hash(39, self.seed) as f64).fract() as f32;
        let jab = keys(cycle, &[(0.0, 0.0), (0.35, -0.35), (0.50, 1.0), (0.72, 0.6), (1.0, 0.0)]);
        p.bend_torso(0.16 + 0.10 * jab, 0.5 * turn + 0.30 - 0.22 * jab, 0.0);
        p.shift.z += 0.07 * jab * still;
        if self.holding[1] == Some(Item::Broom) {
            // Held like a spear, the brush in the monster's face.
            p.hands = [Vec3::new(0.200, 1.120, -0.030 + 0.24 * jab), Vec3::new(-0.020, 1.190, 0.300 + 0.24 * jab)];
        } else {
            p.hands = [Vec3::new(0.140, 1.330, 0.290), Vec3::new(-0.120, 1.340, 0.250 + 0.25 * jab)];
        }
        p.elbows = [Vec3::new(1.0, 0.0, -0.6), Vec3::new(-1.0, -0.3, -0.4)];
        p.look(0.5 * turn - 0.30, 0.02, 0.0);
    }

    /// Iris offset, lid cover, brow height and mouth opening.
    pub(super) fn face(&self) -> ([f32; 2], f32, f32, f32) {
        let fear = [Activity::Stare, Activity::Panic, Activity::Cower, Activity::Down]
            .map(|a| self.w(a))
            .into_iter()
            .sum::<f32>()
            .min(1.0);
        let blink = {
            // Every few seconds, sometimes twice; hardly ever while staring in fear.
            let x = self.clock / (3.1 + 1.6 * hash(43, self.seed) as f64) + hash(44, self.seed) as f64;
            let t = x.fract() as f32 * 4.0;
            let shut = |at: f32| 1.0 - ((t - at).abs() / 0.09).min(1.0);
            let twice = if hash(x.floor() as i64, self.seed) < 0.25 { shut(0.45) } else { 0.0 };
            let first = if fear > 0.5 && hash(x.floor() as i64, self.seed ^ 5) < 0.7 { 0.0 } else { shut(0.12) };
            smooth(0.0, 0.7, first.max(twice))
        };
        let lines = self.holding[0] == Some(Item::Paper) || self.holding[1] == Some(Item::Phone);
        let down = if lines { 0.45 } else { 0.0 };
        let relaxed = 0.26 + 0.22 * down;
        let lid = mix(mix(relaxed, 0.10, fear), 1.0, blink).max(0.75 * self.w(Activity::Cower));
        let dart = 0.30 * self.twitch(0.7, 72) * (1.0 - fear);
        let gaze = [(self.gaze[0] + dart).clamp(-1.0, 1.0), (self.gaze[1] + down).clamp(-1.0, 1.0)];
        let word = (0.5 + 0.5 * (self.clock * 13.0).sin() as f32) * (0.55 + 0.45 * (self.clock * 4.7).sin() as f32);
        let mouth = (self.speaking * word).max(0.55 * self.w(Activity::Stare)).max(1.0 * self.w(Activity::Panic));
        let brow = 0.9 * fear + 0.35 * self.speaking * self.twitch(0.6, 73).max(0.0) - 0.7 * self.w(Activity::Fight);
        (gaze, lid, brow, mouth)
    }

    /// Puts the held things into the hands of a finished pose.
    pub(super) fn place_items(&self, p: &Pose, m: &mut [Mat4; b::COUNT]) {
        let holding = self.in_hands();
        if holding == [None; 2] {
            return;
        }
        let piv = &p.rig.pivots;
        let palms = [0, 1].map(|i| {
            let d = (piv[b::HAND[i]] - piv[b::FOREARM[i]]).normalize();
            let inward = Vec3::new([-1.0, 1.0][i], 0.0, 0.0);
            m[b::HAND[i]].transform_point3(piv[b::HAND[i]] + (d * 0.070 + inward * 0.026) * p.unit)
        });
        let ahead = m[b::TORSO].transform_vector3(Vec3::Z);
        let face = Quat::from_rotation_y(ahead.x.atan2(ahead.z));
        let put = |bone: usize, at: Vec3, r: Quat| {
            Mat4::from_scale_rotation_translation(Vec3::splat(p.unit), r, at) * Mat4::from_translation(-piv[bone])
        };
        let shaft = (palms[0] - palms[1]).normalize_or(Vec3::Y);
        let [left, right] = holding;
        m[b::HELD[0]] = match left {
            Some(Item::Paper) => put(
                b::HELD[0],
                (palms[0] + palms[1]) * 0.5 + face * Vec3::new(0.0, 0.03, 0.0),
                face * Quat::from_rotation_x(0.42),
            ),
            Some(Item::Key) => put(b::HELD[0], palms[0] + face * Vec3::Z * 0.03, m_rot(m[b::HAND[0]], face)),
            _ => put(
                b::HELD[0],
                palms[0],
                face * Quat::from_rotation_x((0.5 * self.drag.x - 0.10 * p.swing).clamp(-0.4, 0.4)),
            ),
        };
        m[b::HELD[1]] = match right {
            Some(Item::Cup) => put(
                b::HELD[1],
                palms[1] + face * Vec3::new(0.018, 0.012, 0.030),
                face * Quat::from_rotation_x(-1.05 * p.sip),
            ),
            Some(Item::Phone) => put(b::HELD[1], palms[1] + face * Vec3::Z * 0.012, face * Quat::from_rotation_x(0.55)),
            Some(Item::Broom) => {
                let r = Quat::from_rotation_arc(Vec3::Y, shaft);
                // Slides through the hands until the bristles touch the floor.
                let slide = if shaft.y > 0.35 {
                    ((0.90 - (palms[1].y - 0.01 - 0.14 * (1.0 - shaft.y * shaft.y).max(0.0).sqrt()) / shaft.y).clamp(-0.30, 0.45)) * (1.0 - self.w(Activity::Fight))
                } else {
                    0.0
                };
                put(b::HELD[1], palms[1] + shaft * slide, r)
            }
            Some(Item::Gun) => {
                let side = Vec3::Y.cross(shaft).normalize_or(Vec3::X);
                let up = shaft.cross(side);
                let r = Quat::from_mat4(&Mat4::from_cols(
                    side.extend(0.0),
                    up.extend(0.0),
                    shaft.extend(0.0),
                    Vec3::ZERO.extend(1.0),
                ));
                put(b::HELD[1], palms[1] - up * 0.02, r)
            }
            Some(Item::OilCan) => {
                let gulp = 0.10 * (self.clock * 11.0).sin() as f32;
                put(b::HELD[1], palms[1], face * Quat::from_rotation_x(1.05 + gulp))
            }
            Some(Item::Tray) => put(b::HELD[1], palms[1] + Vec3::Y * 0.004, face),
            _ => put(b::HELD[1], palms[1], face),
        };
    }

    /// Crawling out of a Rift. The small ones drop and scramble; the tall one takes its time.
    pub(super) fn pose_emerge(&self, p: &mut Pose) {
        let t = self.emerged;
        if self.kind == Kind::Drone {
            let drop = (1.0 - (t / 0.36).powi(2)).max(0.0);
            let air = 1.0 - smooth(0.30, 0.46, t);
            let side = [1.0, -1.0][(self.seed % 2) as usize];
            p.leap += Vec3::Y * 1.15 * drop;
            p.fall = Quat::from_rotation_z(side * 0.9 * air) * Quat::from_rotation_x(2.6 * drop);
            // Any contact with the ground is resolved, but the body is not laid flat.
            p.grounded = p.grounded.max(1.0e-3);
            let scramble = smooth(0.25, 0.40, t) * (1.0 - smooth(0.75, 1.25, t));
            p.shift.y -= 0.13 * scramble;
            p.bend_torso(0.30 * scramble, 0.35 * scramble * self.twitch(9.0, 80), 0.35 * scramble * self.twitch(7.0, 81));
            p.look(0.8 * scramble * self.twitch(8.0, 82), -0.2 * scramble, 0.5 * scramble * self.twitch(6.0, 83));
            for i in 0..2 {
                let sd = [1.0, -1.0][i];
                let paw = (self.clock as f32 * 23.0 + i as f32 * PI).sin();
                p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.36, 0.14 + 0.07 * paw.max(0.0), 0.16 + 0.17 * paw), scramble);
                p.hands[i] = p.hands[i].lerp(Vec3::new(sd * 0.42, 0.62, 0.10), air);
                p.feet[i].at += Vec3::new(sd * 0.07, 0.0, -0.12 * paw) * scramble;
                p.feet[i].lift += 0.06 * paw.max(0.0) * scramble;
            }
            p.jaws = p.jaws.max(0.9 * air).max(0.6 * scramble);
            return;
        }
        // Folded nearly double, it feels for the ground, then unfolds joint by joint.
        let rise = smooth(1.1, 3.3, t);
        let fold = 1.0 - rise;
        let grab = smooth(0.0, 0.7, t);
        p.shift.y -= 1.02 * fold;
        p.shift.z -= 0.22 * fold;
        p.bend_torso(1.15 * fold - 0.13 * smooth(2.7, 3.3, t) * (1.0 - smooth(3.5, 4.2, t)), 0.10 * fold * self.drift(0.8, 1.0), 0.05 * fold);
        p.look(0.0, -0.75 * fold, 0.0);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let reach = smooth(0.35 * i as f32, 0.35 * i as f32 + 0.8, t);
            let claw = Vec3::new(sd * 0.55, 1.62 - 0.10 * i as f32, 0.62 + 0.30 * reach);
            p.hands[i] = p.hands[i].lerp(claw, fold * grab);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd * 0.9, 0.7, -0.4), fold);
            p.hand_turn[i] = p.hand_turn[i].slerp(Quat::from_rotation_x(-0.5), fold * reach);
        }
        // Then it finds the one who watches.
        let found = smooth(3.0, 3.25, t) * (1.0 - smooth(3.9, 4.3, t));
        p.look(self.look[0] * 0.4 * found, 0.18 * found, 0.38 * found);
        p.jaws = p.jaws.max(0.55 * found).max(0.25 * fold);
    }

    /// A blow that landed: the body goes with it for a third of a second.
    pub(super) fn pose_hit(&self, p: &mut Pose) {
        let k = keys(self.since_hit, &[(0.0, 0.0), (0.05, 1.0), (0.16, 0.8), (0.42, 0.0)]);
        if k <= 0.0 {
            return;
        }
        let small = self.kind == Kind::Drone;
        let size = if small { 0.5 } else { 1.0 };
        p.shift += self.kick * 0.16 * size * k;
        p.leap.y += if small { 0.13 * k } else { 0.0 };
        p.bend_torso(self.kick.z * 0.55 * k, 0.55 * k * self.kick.x, -self.kick.x * 0.45 * k);
        p.look(-0.9 * self.kick.x * k, -0.35 * k, 0.5 * k * [1.0, -1.0][(self.seed % 2) as usize]);
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            p.hands[i] += Vec3::new(sd * 0.16, 0.14, 0.18) * size * k;
        }
        p.jaws = p.jaws.max(0.8 * k);
    }

    /// On fire and still alive.
    pub(super) fn pose_burning(&self, p: &mut Pose) {
        let k = self.burning;
        if k < 0.01 {
            return;
        }
        let small = self.kind == Kind::Drone;
        let fury = if small { 1.0 } else { 0.4 };
        p.bend_torso(0.22 * k * self.twitch(6.0, 85) * fury, 0.60 * k * self.twitch(5.0, 86) * fury, 0.40 * k * self.twitch(7.0, 87) * fury);
        p.look(0.7 * k * self.twitch(6.5, 88) * fury, -0.45 * k, 0.3 * k * self.twitch(5.5, 89));
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let beat = (self.clock as f32 * 19.0 + i as f32 * 2.0).sin();
            let to = if small {
                Vec3::new(sd * (0.20 + 0.12 * beat), 0.52 + 0.13 * beat, 0.20)
            } else {
                // Shields the head and walks on.
                Vec3::new(sd * 0.22, 2.42 - 0.35 * i as f32 + 0.03 * beat, 0.42)
            };
            p.hands[i] = p.hands[i].lerp(to, k * if small { 0.85 } else { 0.65 });
        }
        if small {
            p.leap.y += 0.07 * k * (self.clock * 11.0).sin().max(0.0) as f32;
        }
        p.jaws = p.jaws.max(0.9 * k);
    }

    /// Limbs draw in while the body turns to coal.
    pub(super) fn pose_charred(&self, p: &mut Pose, t: f32) {
        let k = smooth(0.35, 1.15, t);
        let quake = (1.0 - smooth(0.7, 1.5, t)) * 0.05;
        for i in 0..2 {
            let sd = [1.0, -1.0][i];
            let sh = p.piv(b::UPPER_ARM[i]);
            let arm = sh.y - p.piv(b::HAND[i]).y;
            let fist = sh + Vec3::new(-sd * arm * 0.12, -arm * 0.10, arm * 0.55);
            p.hands[i] = p.hands[i].lerp(fist + Vec3::Y * quake * self.twitch(15.0, 90 + i as u32), k);
            p.elbows[i] = p.elbows[i].lerp(Vec3::new(sd, -0.8, 0.0), k);
            let hip = p.piv(b::THIGH[i]).y;
            p.feet[i].lift = mix(p.feet[i].lift, hip * [0.52, 0.40][i], k);
            p.feet[i].at.z = mix(p.feet[i].at.z, hip * 0.42, k);
        }
    }
}
