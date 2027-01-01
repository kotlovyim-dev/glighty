//! Lights and effect sprites for one frame, read from the world state. Visual only.

use crate::scenery::{Emit, Emitter, Room};
use bytemuck::{Pod, Zeroable};
use uc_core::{MonsterKind, Vec3};
use uc_ecs::{OilPool, PrimitiveMesh, RiftPortalComponent, World};
use uc_world::WorldTheme;

use crate::RenderFlags;
use crate::surfaces::{Look, Part, is_stand_in, seed_of};

pub(crate) const MAX_LIGHTS: usize = 8;
/// The first lights in the list cast shadows.
pub(crate) const SHADOW_LIGHTS: usize = 2;

/// A dropped core hovers in the simulation. It is drawn lying on the ground under that point.
pub(crate) const CORE_LIES: Vec3 = Vec3::new(0.0, -0.29, 0.0);

/// Burning time of a pool in uc-sim (`OIL_BURN_S`). Only the look of the first second needs it.
const OIL_BURN_S: f32 = 10.0;

const EMBER: [f32; 3] = [1.0, 0.36, 0.06];

/// What the camera and the settings contribute to a frame of effects.
#[derive(Clone, Copy)]
pub(crate) struct FrameView<'a> {
    pub(crate) eye: Vec3,
    pub(crate) time: f32,
    pub(crate) reduced_flash: bool,
    pub(crate) theme: WorldTheme,
    /// Fires that belong to the set dressing: tops of burning drums.
    pub(crate) drum_fires: &'a [Vec3],
    /// 1 = ordinary day: lamps are off, no ash, birds on the square.
    pub(crate) day: f32,
    pub(crate) rift: Option<RiftStage>,
    pub(crate) rooms: &'a [Room],
    pub(crate) emitters: &'a [Emitter],
    /// Per room, counted from 1: shows what the attack left.
    pub(crate) struck: &'a [bool],
    /// Per room: 1 with its lamps burning, 0 without current.
    pub(crate) lit: &'a [f32],
}

/// The opening of a Rift, in seconds of [`RiftStage::age`]:
/// 0 dust and paper are drawn in, 0.25 a white crack climbs, 1.7 the burning tear, a flood of
/// light and a ring of dust over the ground (`RIFT_TEAR` in common.wgsl), 2 stones lift,
/// 4.2 the steady wound.
const CRACK_AT: f32 = 0.25;
const TEAR_AT: f32 = 1.7;
const STEADY_AT: f32 = 4.2;
/// Age of a Rift that was open before the level began.
const LONG_AGO: f32 = 1000.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct RiftStage {
    pub(crate) pos: Vec3,
    /// Seconds since it began to open, -1 while it is shut.
    pub(crate) age: f32,
    /// How far it has escalated, 0 to 1.
    pub(crate) grow: f32,
}

fn ramp(from: f32, to: f32, x: f32) -> f32 {
    let k = ((x - from) / (to - from)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// What the renderer remembers about the Rift of a level. The simulation stops its own clock
/// during a cinematic, and the opening is shown in one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RiftClock {
    /// The player has seen this level with its Rift shut.
    was_shut: bool,
    /// Visual time of the first frame that showed it open.
    opened: Option<f32>,
    now: f32,
}

impl RiftClock {
    pub(crate) fn tick(mut self, world: &World, now: f32) -> Self {
        let open = world.rift_portals.values().any(|r| r.active);
        if !open {
            self.was_shut |= !world.rift_portals.is_empty();
            self.opened = None;
        } else if self.opened.is_none_or(|t| now < t) {
            self.opened = Some(now);
        }
        self.now = now;
        self
    }

    /// Seconds since a Rift began to open, -1 while it is shut.
    pub(crate) fn age(&self, rift: &RiftPortalComponent) -> f32 {
        if !rift.active {
            -1.0
        } else if !self.was_shut && rift.escalation_timer <= 0.0 {
            LONG_AGO
        } else if self.was_shut {
            let seen = self.opened.map_or(0.0, |t| self.now - t);
            rift.escalation_timer.max(seen)
        } else {
            rift.escalation_timer
        }
    }
}

/// How the light of the wound swells when it opens and settles again, 0 to 1.
fn surge(age: f32) -> f32 {
    ramp(TEAR_AT, TEAR_AT + 0.7, age) * (1.0 - ramp(TEAR_AT + 2.2, TEAR_AT + 9.0, age))
}

/// How far the black rocks have grown out of the ground.
pub(crate) fn rocks_up(age: f32) -> f32 {
    ramp(TEAR_AT + 0.3, STEADY_AT, age)
}

/// The Rift the frame is about: an open one if there is any, the nearest first.
pub(crate) fn rift_stage(world: &World, eye: Vec3, clock: RiftClock) -> Option<RiftStage> {
    let mut best: Option<(bool, f32, RiftStage)> = None;
    for (eid, rift) in &world.rift_portals {
        let Some(tf) = world.transforms.get(eid).filter(|_| !rift.sealed) else {
            continue;
        };
        let stage = RiftStage {
            pos: tf.position,
            age: clock.age(rift),
            grow: (rift.escalation_timer / rift.max_escalation.max(1.0)).clamp(0.0, 1.0),
        };
        let far = tf.position.distance(eye);
        if best.is_none_or(|(open, d, _)| (rift.active, -far) > (open, -d)) {
            best = Some((rift.active, far, stage));
        }
    }
    best.map(|(.., stage)| stage)
}

/// How far the fire has run across a pool: 0 just lit, 1 burning all over.
pub(crate) fn fire_spread(pool: &OilPool) -> f32 {
    let age = (OIL_BURN_S - pool.burn_remaining).max(0.0);
    (age * 3.2 / (pool.radius * 2.0).max(0.5)).clamp(0.0, 1.0)
}

/// Where on that way a point of the pool lies. The shader has the same line.
fn fire_line(offset: Vec3, radius: f32, seed: f32) -> f32 {
    let a = seed * std::f32::consts::TAU;
    (offset.x * a.cos() + offset.z * a.sin()) / radius.max(0.01) * 0.5 + 0.5
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameLight {
    pub(crate) pos: Vec3,
    pub(crate) color: [f32; 3],
    pub(crate) intensity: f32,
    pub(crate) radius: f32,
    /// Anything closer to the lamp than this casts no shadow (its own cage and glass).
    pub(crate) near: f32,
    /// The hero's own lantern: the hero must not black out the pool of light.
    pub(crate) carried: bool,
}

/// Gentle flame movement. All parts are slower than 3 Hz and small.
fn flicker(time: f32, seed: f32, view: FrameView) -> f32 {
    if view.reduced_flash {
        return 1.0;
    }
    let a = (time * 5.1 + seed * 50.0).sin();
    let b = (time * 9.7 + seed * 91.0).sin();
    let c = (time * 14.9 + seed * 17.0).sin();
    1.0 + 0.045 * a + 0.035 * b + 0.025 * c
}

/// Where the hero's lantern hangs. `glass` is the centre of the glowing lantern part of the
/// posed hero mesh; without one the lantern sits in the right hand, turned with the hero.
pub(crate) fn lantern_position(world: &World, glass: Option<Vec3>) -> Option<Vec3> {
    let pid = world.primary_player()?;
    let tf = world.transforms.get(&pid)?;
    let p = world.players.get(&pid)?;
    if !p.lantern_lit {
        return None;
    }
    let fwd = Vec3::new(-p.yaw.sin(), 0.0, -p.yaw.cos());
    let right = Vec3::new(p.yaw.cos(), 0.0, -p.yaw.sin());
    let mut at = glass.unwrap_or(
        tf.position + right * 0.28 + fwd * 0.28 + Vec3::Y * if p.crouching { 0.55 } else { 0.85 },
    );
    // Stay inside the body's collision radius, or the lamp would light the inside of a wall.
    let mut side = at - tf.position;
    side.y = 0.0;
    if side.length() > 0.32 {
        side = side.normalize() * 0.32;
        at = Vec3::new(tf.position.x + side.x, at.y, tf.position.z + side.z);
    }
    Some(at + Vec3::Y * 0.12)
}

/// The lights that matter for this frame: the lantern always first, then the strongest near the camera.
pub(crate) fn gather_lights(
    world: &World,
    view: FrameView,
    lantern: Option<Vec3>,
) -> Vec<FrameLight> {
    let focus = world
        .primary_player()
        .and_then(|pid| world.transforms.get(&pid))
        .map(|tf| tf.position)
        .filter(|p| (*p - view.eye).length() < 6.0)
        .unwrap_or(view.eye);

    let mut others: Vec<(f32, FrameLight)> = Vec::new();
    let mut push = |light: FrameLight| {
        if light.intensity > 0.01 {
            let gap = ((light.pos - focus).length() - light.radius * 0.5).max(0.0);
            // The lamps of the room one stands in come first: they get the real shadows.
            let here = view
                .rooms
                .iter()
                .any(|r| r.holds(focus) && r.holds(light.pos));
            others.push((
                light.intensity * light.radius / (1.0 + gap * gap * 0.02)
                    * if here { 4.0 } else { 1.0 },
                light,
            ));
        }
    };
    for (eid, light) in &world.lights {
        let Some(tf) = world.transforms.get(eid) else {
            continue;
        };
        // The simulation leaves a light behind when an oil fire burns out.
        let dead_fire = !world.names.contains_key(eid)
            && world.oil_pools.iter().any(|(oid, pool)| {
                !pool.ignited
                    && world
                        .transforms
                        .get(oid)
                        .is_some_and(|o| (o.position - tf.position).length() < 1.5)
            });
        if dead_fire {
            continue;
        }
        // City lamps are pale. Only fires and Rifts keep their colour.
        let lamp = world.names.get(eid).is_some_and(|n| is_city_lamp(&n.0));
        if lamp && view.theme == WorldTheme::ModernCity {
            let name = world.names.get(eid).map(|n| n.0.as_str()).unwrap_or("");
            if let Some(room) = view.rooms.iter().find(|r| r.holds(tf.position)) {
                // Without current a lamp takes no place among the nearest eight.
                if light.intensity <= 0.01 {
                    continue;
                }
                push(room_light(name, tf.position, light, room, view));
                continue;
            }
            push(FrameLight {
                pos: tf.position,
                color: [0.74, 0.80, 0.86],
                // Street lamps are off by day.
                intensity: light.intensity * 0.92 * (1.0 - view.day),
                radius: light.radius,
                near: 0.45,
                carried: false,
            });
            continue;
        }
        let own = world.names.get(eid).is_some_and(|n| n.0.contains("rift"));
        if let Some(r) = view
            .rift
            .filter(|r| own && r.age >= 0.0 && r.pos.distance(tf.position) < 6.0)
        {
            // White while it is only a crack, then the whole square is lit from the wound.
            let white = 1.0 - ramp(TEAR_AT - 0.1, TEAR_AT + 0.5, r.age);
            let torn = ramp(TEAR_AT, TEAR_AT + 0.7, r.age);
            let power = 1.1 * ramp(CRACK_AT, TEAR_AT, r.age) * white
                + torn * 4.5
                + surge(r.age) * if view.reduced_flash { 4.0 } else { 11.0 };
            push(FrameLight {
                pos: r.pos + Vec3::Y * 3.6,
                color: [1.0, 0.36 + 0.60 * white, 0.07 + 0.90 * white],
                intensity: power * flicker(view.time, 0.61, view),
                radius: light.radius.max(18.0) + 24.0 * surge(r.age) + 6.0 * white,
                near: 1.2,
                carried: false,
            });
            continue;
        }
        let warm = light.color[0] > light.color[2] * 1.5;
        push(FrameLight {
            pos: tf.position,
            color: light.color,
            intensity: light.intensity
                * if warm {
                    flicker(view.time, seed_of(eid.index as u64), view)
                } else {
                    1.0
                },
            radius: light.radius,
            near: 0.45,
            carried: false,
        });
    }
    for (i, pos) in view.drum_fires.iter().enumerate() {
        push(FrameLight {
            pos: *pos + Vec3::Y * 0.45,
            color: EMBER,
            intensity: 1.0 * flicker(view.time, seed_of(i as u64 + 300), view),
            radius: 6.5,
            near: 0.6,
            carried: false,
        });
    }
    // Monster cores light the ground under them: a threat you can place in the dark.
    for (eid, m) in &world.monsters {
        if !m.alive {
            continue;
        }
        let Some(tf) = world.transforms.get(eid) else {
            continue;
        };
        let (height, intensity, radius) = match m.kind {
            MonsterKind::Drone => (0.75, 0.40, 2.6),
            MonsterKind::Stalker => (1.75, 0.60, 4.0),
        };
        let burning = m.burn_timer > 0.0;
        push(FrameLight {
            pos: tf.position + Vec3::Y * height,
            color: EMBER,
            intensity: if burning { 1.5 } else { intensity },
            radius: if burning { 6.0 } else { radius },
            near: 0.6,
            carried: false,
        });
    }
    others.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut out = Vec::with_capacity(MAX_LIGHTS);
    if let Some(pos) = lantern {
        out.push(FrameLight {
            pos,
            color: [1.0, 0.56, 0.22],
            intensity: 1.75 * flicker(view.time, 0.37, view),
            radius: 10.5,
            near: 0.05,
            carried: true,
        });
    }
    out.extend(others.into_iter().map(|(_, l)| l));
    out.truncate(MAX_LIGHTS);
    out
}

#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    Tear = 0,
    Flame = 1,
    Ember = 2,
    Ash = 3,
    Mist = 4,
    Smoke = 5,
    Glass = 6,
    /// Sunlight standing in the air behind a window.
    Shaft = 7,
    Bird = 8,
    Paper = 9,
    Stone = 10,
    Dust = 11,
    Mote = 12,
    Steam = 13,
    Drip = 14,
    Tap = 15,
    Moth = 16,
    /// Air lit up around a lamp.
    Glow = 17,
    /// White spark on something worth picking up.
    Glint = 18,
    /// Light of a Rift or a core standing in the air. The seed is how white it is.
    Flare = 19,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Sprite {
    pub(crate) pos_kind: [f32; 4],
    pub(crate) shape: [f32; 4],
}

fn sprite(kind: Kind, pos: Vec3, half: [f32; 2], seed: f32, strength: f32) -> Sprite {
    Sprite {
        pos_kind: [pos.x, pos.y, pos.z, kind as u32 as f32],
        shape: [half[0], half[1], seed, strength],
    }
}

/// Level boxes that stand for a Rift tear. They are replaced by the tear effect.
pub(crate) fn is_tear_box(world: &World, id: uc_core::EntityId) -> bool {
    world
        .styles
        .get(&id)
        .is_some_and(|s| s.material_id == 10 && s.ember_intensity > 0.0)
        && !world.rift_portals.contains_key(&id)
}

/// Swing of a lamp on its cord, per metre of cord. `place` in ink_ember.wgsl has the same line.
fn sway(at: Vec3, view: FrameView) -> Vec3 {
    let amp = 0.012 + 0.075 * (1.0 - view.day);
    let q = at.x * 1.7 + at.z * 2.3;
    Vec3::new(
        (view.time * 1.55 + q).sin(),
        0.0,
        0.45 * (view.time * 1.17 + q * 2.0).sin(),
    ) * amp
}

/// Lamp inside a room. After the attack the current is weak: some lamps sink, one in a few
/// stutters slowly. Homes keep a warm lamp burning.
fn room_light(
    name: &str,
    at: Vec3,
    light: &uc_ecs::PointLight,
    room: &Room,
    view: FrameView,
) -> FrameLight {
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let grim = 1.0 - view.day;
    let warm =
        matches!(room.look, Look::Flat | Look::Cafe | Look::Kitchen) || has(&["warm", "safe"]);
    let safe = room.look == Look::Flat || has(&["safe"]);
    let own = seed_of(
        name.bytes()
            .fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b.into())),
    );
    let mut power = if safe { 1.0 } else { 1.0 - 0.38 * grim };
    let stutters = has(&["flicker"]) || (!safe && grim > 0.5 && own < 0.22);
    if stutters {
        // Two slow waves that rarely meet: about one dip a second, never fully dark.
        let t = view.time + own * 50.0;
        let dip = ((t * 6.1).sin() * (t * 2.3).sin()).max(0.0);
        power *= if view.reduced_flash {
            0.8
        } else {
            1.0 - 0.72 * ramp(0.35, 0.75, dip)
        };
    }
    // Caged lamps are screwed down, shades hang.
    let hangs = matches!(
        room.look,
        Look::Cafe | Look::Kitchen | Look::Flat | Look::Laundry | Look::Tent
    );
    let mut pos = at;
    pos.y = pos.y.min(room.hi.y - 0.22);
    if hangs {
        pos += sway(at, view) * (room.hi.y - pos.y).max(0.0);
    }
    FrameLight {
        pos,
        color: if warm {
            [0.97, 0.83, 0.62]
        } else {
            [0.84, 0.87, 0.86]
        },
        // Level lights are set for streets. Small rooms can take more.
        intensity: light.intensity * power * 1.45,
        radius: light.radius,
        near: 0.12,
        carried: false,
    }
}

/// Steam, drops, moths, smoke and the glow of lamps in the rooms close by.
fn room_life(view: FrameView, extra: bool, solid: &mut Vec<Sprite>, haze: &mut Vec<Sprite>) {
    for (i, e) in view.emitters.iter().enumerate() {
        let far = e.pos.distance(view.eye);
        let hit = view.struck.get(e.zone as usize).copied().unwrap_or(false);
        if far > 18.0 || (e.phase == 1 && hit) || (e.phase == 2 && !hit) {
            continue;
        }
        let near = 1.0 - ramp(13.0, 18.0, far);
        let s = |k: u64| seed_of(i as u64 * 97 + k + 12_000);
        match e.kind {
            Emit::Glow | Emit::Dial
                if e.zone > 0
                    && view.lit.get(e.zone as usize - 1).copied().unwrap_or(1.0) < 0.05
                    && e.kind == Emit::Glow => {}
            Emit::Dial => haze.push(sprite(Kind::Glow, e.pos, [0.10, 0.10], s(0), 0.5 * near)),
            Emit::Glow => {
                let at = e.pos + sway(e.pos, view) * 0.6;
                haze.push(sprite(Kind::Glow, at, [0.85, 0.85], s(0), 0.13 * near));
            }
            _ if !extra => {}
            Emit::Steam => {
                for k in 0..5 {
                    haze.push(sprite(Kind::Steam, e.pos, [0.05, 0.34], s(k), 0.30 * near));
                }
            }
            Emit::Smoke => {
                for k in 0..5 {
                    haze.push(sprite(Kind::Smoke, e.pos, [1.4, 0.7], s(k), 0.40 * near));
                }
            }
            Emit::Drip => solid.push(sprite(Kind::Drip, e.pos, [0.006, 0.016], s(0), near)),
            Emit::Tap => solid.push(sprite(
                Kind::Tap,
                e.pos - Vec3::Y * 0.12,
                [0.007, 0.12],
                s(0),
                near,
            )),
            Emit::Moths => {
                for k in 0..3 {
                    solid.push(sprite(Kind::Moth, e.pos, [0.016, 0.012], s(k), near));
                }
            }
        }
    }
}

/// Street lamps and lanterns of a level, as opposed to fires, Rifts and unnamed effect lights.
fn is_city_lamp(name: &str) -> bool {
    !name.is_empty()
        && !["rift", "fire", "brazier", "core", "ember"]
            .iter()
            .any(|k| name.contains(k))
}

/// Everything around a Rift besides the tear itself: birds that leave, dust and paper that
/// rise, stones that hang in the air.
fn opening(
    rift: RiftStage,
    view: FrameView,
    extra: bool,
    solid: &mut Vec<Sprite>,
    haze: &mut Vec<Sprite>,
) {
    let age = rift.age;
    let near = rift.pos.distance(view.eye);
    if near > 220.0 {
        return;
    }
    // Birds peck on the square, and are gone two seconds before anybody understands why.
    let calm = if age < 0.0 { view.day } else { 1.0 };
    if extra && calm > 0.05 && age < 9.0 {
        for i in 0..46u64 {
            let (s, q) = (seed_of(i * 5 + 8100), seed_of(i * 7 + 8300));
            let a = s * std::f32::consts::TAU * 3.0;
            let far = 4.0 + 15.0 * q.sqrt();
            let mut at = rift.pos + Vec3::new(a.cos() * far, 0.10, a.sin() * far);
            // One in four is already in the air, turning over the roofs.
            let circling = i % 4 == 0;
            let gone = age - 0.15 - 0.9 * s;
            let mut wing = 0.0;
            if circling {
                let t = view.time * (0.16 + 0.06 * q) + s * 40.0;
                let r = 14.0 + 16.0 * q;
                at = rift.pos + Vec3::new(t.cos() * r, 17.0 + 9.0 * s, t.sin() * r);
                wing = 1.0;
            }
            if gone > 0.0 {
                let out = Vec3::new(a.cos() + 0.4 * (q - 0.5), 0.0, a.sin()).normalize_or_zero();
                at += out * (gone * 5.0 + gone * gone * 0.8) + Vec3::Y * (gone * (3.0 + 2.6 * q));
                wing = 1.0;
            }
            let size = 0.15 + 0.05 * q;
            let shown = calm * (1.0 - ramp(6.0, 9.0, age));
            // The sign of the half height tells the shader whether the wings are open.
            let half = [
                size * (1.0 + 0.9 * wing),
                if wing > 0.0 { -size } else { size * 0.8 },
            ];
            solid.push(sprite(Kind::Bird, at, half, s, shown));
        }
    }
    if age < 0.0 {
        return;
    }
    let fade = 1.0 - ramp(14.0, 24.0, age);
    if extra && fade > 0.0 {
        // First everything loose slides towards the crack, then the tear throws it out again.
        let drawn = (age / TEAR_AT).clamp(0.0, 1.0).powi(2);
        let t = (age - TEAR_AT).max(0.0);
        for i in 0..90u64 {
            let (s, q) = (seed_of(i * 11 + 9100), seed_of(i * 13 + 9300));
            let near = 1.6 + 2.2 * q;
            let start = 4.0 + 26.0 * s;
            let thrown = (7.0 + 20.0 * q) * (1.0 - (-1.5 * t).exp());
            let r = start + (near - start) * drawn * (0.55 + 0.45 * q) + thrown;
            let a = i as f32 * 2.399_963 + 1.4 * drawn + 0.10 * t * (q - 0.3);
            let lift = drawn * (0.3 + 3.4 * s);
            let up = (2.0 + 7.5 * s) * (1.0 - (-2.2 * t).exp());
            let sway = 0.25 * (age * 1.7 + s * 9.0).sin() * drawn;
            let y = (lift + up + sway - (0.50 + 0.35 * q) * t).max(0.03);
            let at = rift.pos + Vec3::new(a.cos() * r, 0.05 + y, a.sin() * r);
            // None of it may slap against the lens.
            let clear = ramp(3.0, 5.0, at.distance(view.eye));
            solid.push(sprite(Kind::Paper, at, [0.16, 0.21], s, fade * clear));
        }
        for i in 0..34u64 {
            let (s, q) = (seed_of(i * 17 + 9500), seed_of(i * 19 + 9700));
            let a = i as f32 * 2.399_963 + 0.8 * drawn;
            let ring = (t * 15.0).min(30.0);
            let r = 1.5 + 4.0 * q + 13.0 * (1.0 - drawn) * (0.4 + s) + ring;
            let at = rift.pos + Vec3::new(a.cos() * r, 0.7 + 1.0 * s, a.sin() * r);
            let k = 0.50 * ramp(0.0, 0.9, age) * (1.0 - ring / 31.0);
            let wide = 1.0 + ring * 0.03;
            haze.push(sprite(
                Kind::Dust,
                at,
                [(1.8 + 1.6 * s) * wide, (1.1 + 0.9 * q) * wide],
                s,
                k,
            ));
        }
    }
    // Pieces of the street that forgot to fall. They stay as long as the wound does.
    for i in 0..30u64 {
        let (s, q) = (seed_of(i * 23 + 9900), seed_of(i * 29 + 9950));
        let up = ramp(TEAR_AT + 0.2 + 1.2 * s, STEADY_AT + 1.0 + s, age);
        if up <= 0.0 {
            continue;
        }
        let a = i as f32 * 2.399_963 + view.time * 0.03 * (q - 0.5);
        let r = 2.4 + 4.6 * q * (1.0 + 0.4 * rift.grow);
        let y = up * (0.8 + 7.2 * s) + 0.10 * (view.time * 0.7 + s * 30.0).sin();
        let size = 0.10 + 0.34 * q * q;
        let at = rift.pos + Vec3::new(a.cos() * r, y, a.sin() * r);
        solid.push(sprite(
            Kind::Stone,
            at,
            [size, size * (0.7 + 0.5 * s)],
            s,
            1.0,
        ));
    }
}

/// Panes of the cafe, and the sun that stands in the air behind them.
fn glazing(world: &World, view: FrameView, extra: bool, out: &mut Vec<Sprite>) {
    for (eid, name) in &world.names {
        let part = Part::of(&name.0);
        if !matches!(part, Some(Part::CafeWindow | Part::RoomWindow)) {
            continue;
        }
        let (Some(tf), Some(PrimitiveMesh::Box { half_extents: h })) =
            (world.transforms.get(eid), world.meshes.get(eid))
        else {
            continue;
        };
        if tf.position.distance(view.eye) > 60.0 {
            continue;
        }
        let along_z = h.z > h.x;
        let across = if along_z { Vec3::X } else { Vec3::Z };
        let zone = view.rooms.iter().position(|r| {
            [-0.4, 0.4]
                .iter()
                .any(|k| r.holds(tf.position + across * *k))
        });
        let Some(zone) = zone else {
            continue;
        };
        let room = &view.rooms[zone];
        let inside = room.holds(view.eye);
        let hit = view.struck.get(zone + 1).copied().unwrap_or(false) && room.look != Look::Flat;
        // The seed carries which way the pane runs and whether it is cracked.
        let way = if along_z { 0.75 } else { 0.25 } + if hit { 0.1 } else { 0.0 };
        let wide = h.x.max(h.z);
        let (at, tall) = (tf.position, h.y);
        let power = if inside { 0.38 } else { 1.0 };
        out.push(sprite(Kind::Glass, at, [wide, tall], way, power));
        let beam = 0.012 + 0.038 * view.day;
        if extra {
            for k in 0..3 {
                let at = at + Vec3::Y * tall * (0.55 - 0.55 * k as f32);
                out.push(sprite(Kind::Shaft, at, [wide * 0.94, 2.6], way, beam));
            }
        }
    }
    if let Some(room) = view
        .rooms
        .iter()
        .find(|r| r.holds(view.eye))
        .filter(|_| extra)
    {
        let k = if room.windows.is_some() {
            0.25 + 0.25 * view.day
        } else {
            0.18
        };
        for i in 0..60u64 {
            let (a, b, c) = (seed_of(i + 7000), seed_of(i + 7100), seed_of(i + 7200));
            let at = room.lo + (room.hi - room.lo) * Vec3::new(a, 0.15 + 0.75 * b, c);
            out.push(sprite(Kind::Mote, at, [0.0035, 0.0035], b, k));
        }
    }
}

/// Now and then a small white spark runs over things the hero can take.
fn glints(world: &World, view: FrameView, out: &mut Vec<Sprite>) {
    for (eid, name) in &world.names {
        if !name.0.starts_with("item_") {
            continue;
        }
        let Some(tf) = world.transforms.get(eid) else {
            continue;
        };
        let to_eye = view.eye - tf.position;
        let far = to_eye.length();
        if far > 11.0 {
            continue;
        }
        let at = tf.position + Vec3::Y * 0.07 + to_eye * (0.16 / far.max(0.2)).min(0.5);
        let size = 0.07 + 0.010 * far;
        let power = ramp(0.5, 1.2, far) * (1.0 - ramp(8.0, 11.0, far));
        out.push(sprite(
            Kind::Glint,
            at,
            [size, size],
            seed_of(eid.index as u64),
            power,
        ));
    }
}

/// Soft light around the cores that monsters leave behind, and around a ringing bell.
fn core_glow(world: &World, view: FrameView, out: &mut Vec<Sprite>) {
    for (eid, core) in &world.remnant_pickups {
        let Some(tf) = world.transforms.get(eid).filter(|_| !core.collected) else {
            continue;
        };
        let far = tf.position.distance(view.eye);
        if far > 30.0 {
            continue;
        }
        let s = seed_of(eid.index as u64);
        let breath = 1.0 + 0.16 * (view.time * 1.9 + s * 40.0).sin();
        let at = tf.position + CORE_LIES + Vec3::Y * 0.04;
        let near = ramp(0.5, 1.6, far);
        out.push(sprite(
            Kind::Flare,
            at,
            [0.42, 0.42],
            0.0,
            0.42 * breath * near,
        ));
    }
    // A thrown bell is a small steel thing: a pale shimmer shows where it rings.
    for eid in world.bell_decoys.keys() {
        if let Some(tf) = world.transforms.get(eid) {
            let beat = 0.34 + 0.10 * (view.time * 7.0).sin();
            out.push(sprite(Kind::Flare, tf.position, [0.55, 0.55], 1.0, beat));
        }
    }
}

/// Every effect sprite for this frame, in drawing order.
pub(crate) fn gather_sprites(world: &World, view: FrameView, flags: RenderFlags) -> Vec<Sprite> {
    let mut out = Vec::new();
    let mut fires: Vec<Sprite> = Vec::new();
    let mut embers: Vec<Sprite> = Vec::new();
    let extra = flags.particles;

    if extra && view.day < 0.98 {
        for i in 0..34u64 {
            let s = seed_of(i + 900);
            out.push(sprite(
                Kind::Mist,
                Vec3::ZERO,
                [3.4 + s * 2.4, 0.55 + s * 0.35],
                s,
                0.26 * (1.0 - view.day),
            ));
        }
    }

    let tear = |pos: Vec3,
                half: [f32; 2],
                seed: f32,
                open: f32,
                fires: &mut Vec<Sprite>,
                embers: &mut Vec<Sprite>| {
        fires.push(sprite(Kind::Tear, pos, half, seed, open));
        if extra && open > 0.5 {
            for i in 0..46u64 {
                let s = seed_of(i * 7 + (seed * 1000.0) as u64);
                embers.push(sprite(
                    Kind::Ember,
                    pos - Vec3::Y * (half[1] * 0.85),
                    [half[0] * 1.25, half[1] * 2.3],
                    s,
                    1.0,
                ));
            }
        }
    };
    for (eid, rift) in &world.rift_portals {
        if let Some(tf) = world.transforms.get(eid)
            && rift.active
            && !rift.sealed
        {
            // Grows with the escalation, so the rising danger can be seen.
            let grow = (rift.escalation_timer / rift.max_escalation.max(1.0)).clamp(0.0, 1.0);
            let age = match view.rift {
                Some(r) if r.pos == tf.position => r.age,
                _ => LONG_AGO,
            };
            if age < CRACK_AT {
                continue;
            }
            // First a hairline that climbs, then the tear pulls it open with a last jerk.
            let climb = 0.20 + 0.80 * ramp(CRACK_AT, TEAR_AT - 0.3, age);
            let k = ramp(TEAR_AT, TEAR_AT + 0.9, age);
            let open = 0.03 + 0.97 * (k + 0.22 * (k * std::f32::consts::PI).sin());
            let h = (3.9 + 0.6 * grow) * climb;
            let wide = 2.3 + 0.5 * grow;
            let mid = tf.position + Vec3::Y * (h + 0.10);
            let seed = seed_of(eid.index as u64);
            if view.theme == WorldTheme::ModernCity {
                let white = 1.0 - ramp(TEAR_AT, TEAR_AT + 0.4, age);
                let calm = if view.reduced_flash { 0.55 } else { 1.0 };
                let glow = 0.34 * ramp(CRACK_AT, TEAR_AT, age) * white
                    + k * (0.30 + 0.55 * surge(age) * calm);
                let half = h * (1.5 + 0.9 * k);
                out.push(sprite(Kind::Flare, mid, [half, half], white, glow));
                // A column of light up to the clouds: it can be found from any street.
                if k > 0.0 {
                    let beam = k * (0.10 + 0.34 * surge(age) * calm);
                    let at = tf.position + Vec3::Y * 34.0;
                    out.push(sprite(Kind::Flare, at, [3.4, 36.0], white, beam));
                }
                // The edges burn.
                if extra && k > 0.05 {
                    for i in 0..26u64 {
                        let (s, q) = (seed_of(i * 31 + 77), seed_of(i * 37 + 91));
                        let y = -0.86 + 1.62 * (i as f32 + s) / 26.0;
                        let edge = if i % 2 == 0 { 1.0 } else { -1.0 };
                        let out_x = wide * 0.26 * (1.0 - y * y).max(0.0) * k * edge;
                        let to_eye = view.eye - tf.position;
                        let side = Vec3::new(to_eye.z, 0.0, -to_eye.x).normalize_or_zero();
                        let tall = k * (0.34 + 0.50 * q);
                        fires.push(sprite(
                            Kind::Flame,
                            mid + Vec3::Y * (y * h + tall * 0.6)
                                + side * out_x
                                + to_eye.normalize_or_zero() * 0.15,
                            [tall * 0.55, tall],
                            s,
                            1.0,
                        ));
                    }
                }
            }
            tear(mid, [wide, h], seed, open, &mut fires, &mut embers);
        }
    }
    for (eid, mesh) in &world.meshes {
        let name = world.names.get(eid).map(|n| n.0.as_str()).unwrap_or("");
        if !is_tear_box(world, *eid) || !name.contains("core") {
            continue;
        }
        if let (PrimitiveMesh::Box { half_extents }, Some(tf)) = (mesh, world.transforms.get(eid)) {
            tear(
                tf.position + Vec3::Y * 0.15,
                [half_extents.y * 0.62, half_extents.y * 1.12],
                seed_of(eid.index as u64),
                1.0,
                &mut fires,
                &mut embers,
            );
        }
    }

    if view.theme == WorldTheme::ModernCity {
        if let Some(rift) = view.rift {
            opening(rift, view, extra, &mut fires, &mut out);
        }
        glazing(world, view, extra, &mut fires);
        room_life(view, extra, &mut fires, &mut out);
        glints(world, view, &mut out);
    }
    core_glow(world, view, &mut out);

    for (eid, pool) in &world.oil_pools {
        let Some(tf) = world.transforms.get(eid) else {
            continue;
        };
        if !pool.ignited {
            continue;
        }
        // The fire sinks before it goes out: a warning that the trap is ending.
        let strength = (pool.burn_remaining / 1.6).clamp(0.25, 1.0);
        let count = ((pool.radius * pool.radius * 5.0) as u64).clamp(10, 30);
        let run = fire_spread(pool) * 1.15;
        let pool_seed = seed_of(eid.index as u64 * 64);
        for i in 0..count {
            let s = seed_of(i * 13 + eid.index as u64);
            let ang = i as f32 * 2.399_963;
            let r = ((i as f32 + 0.5) / count as f32).sqrt() * pool.radius * 0.88;
            let here = Vec3::new(ang.cos() * r, 0.0, ang.sin() * r);
            // Flames stand up one after another as the front reaches them.
            let lit = ramp(0.0, 0.18, run - fire_line(here, pool.radius, pool_seed));
            if lit <= 0.0 {
                continue;
            }
            let h = lit
                * (0.50 + 0.85 * s * s + 0.35 * (1.0 - r / pool.radius))
                * (0.45 + 0.55 * strength);
            fires.push(sprite(
                Kind::Flame,
                tf.position + Vec3::new(ang.cos() * r, h - 0.10, ang.sin() * r),
                [h * 0.46 + 0.16, h],
                s,
                1.0,
            ));
        }
        if extra {
            for i in 0..36u64 {
                let s = seed_of(i * 29 + eid.index as u64 + 5);
                embers.push(sprite(
                    Kind::Ember,
                    tf.position,
                    [pool.radius, 4.2],
                    s,
                    strength,
                ));
            }
            for i in 0..16u64 {
                let s = seed_of(i * 31 + eid.index as u64 + 77);
                out.push(sprite(
                    Kind::Smoke,
                    tf.position,
                    [1.1, 1.0],
                    s,
                    0.85 * strength * run.min(1.0),
                ));
            }
        }
    }

    for (eid, m) in &world.monsters {
        if !m.alive || m.burn_timer <= 0.0 {
            continue;
        }
        let Some(tf) = world.transforms.get(eid) else {
            continue;
        };
        let tall = match m.kind {
            MonsterKind::Drone => 0.9,
            MonsterKind::Stalker => 2.9,
        };
        for i in 0..7u64 {
            let s = seed_of(i * 17 + eid.index as u64);
            let ang = i as f32 * 2.399_963;
            let y = tall * (0.15 + 0.75 * i as f32 / 7.0);
            fires.push(sprite(
                Kind::Flame,
                tf.position + Vec3::new(ang.cos() * 0.22, y, ang.sin() * 0.22),
                [0.20 + 0.10 * s, 0.42 + 0.2 * s],
                s,
                1.0,
            ));
        }
    }

    for (i, pos) in view.drum_fires.iter().enumerate() {
        let extra = extra && pos.distance(view.eye) < 60.0;
        for k in 0..5u64 {
            let s = seed_of(i as u64 * 41 + k + 600);
            let ang = k as f32 * 2.399_963;
            let h = 0.20 + 0.16 * s;
            fires.push(sprite(
                Kind::Flame,
                *pos + Vec3::new(ang.cos() * 0.12, h - 0.05, ang.sin() * 0.12),
                [h * 0.5 + 0.05, h],
                s,
                0.9,
            ));
        }
        if extra {
            for k in 0..10u64 {
                let s = seed_of(i as u64 * 43 + k + 700);
                embers.push(sprite(Kind::Ember, *pos, [0.25, 2.2], s, 0.7));
            }
        }
    }

    // Small flames in the street lamps.
    for (eid, style) in &world.styles {
        if world.names.get(eid).is_some_and(|n| is_stand_in(&n.0)) {
            continue;
        }
        if view.theme == WorldTheme::AncientAbyss
            && style.material_id == 6
            && style.ember_intensity > 0.0
            && let Some(tf) = world.transforms.get(eid)
        {
            fires.push(sprite(
                Kind::Flame,
                tf.position + Vec3::Y * 0.03,
                [0.075, 0.15],
                seed_of(eid.index as u64),
                1.0,
            ));
        }
    }

    // Far fires first, so nearer flames cover them.
    fires.sort_by(|a, b| {
        let d = |s: &Sprite| {
            (Vec3::new(s.pos_kind[0], s.pos_kind[1], s.pos_kind[2]) - view.eye).length_squared()
        };
        d(b).total_cmp(&d(a))
    });
    out.append(&mut fires);
    out.append(&mut embers);
    if extra && view.day < 0.98 {
        for i in 0..150u64 {
            out.push(sprite(
                Kind::Ash,
                Vec3::ZERO,
                [0.01, 0.01],
                seed_of(i + 4000),
                0.55 * (1.0 - view.day),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use uc_core::WorldId;
    use uc_ecs::{OilPool, PlayerState, PointLight, Transform3D};

    const VIEW: FrameView<'static> = FrameView {
        eye: Vec3::ZERO,
        time: 0.0,
        reduced_flash: false,
        theme: WorldTheme::AncientAbyss,
        drum_fires: &[],
        day: 0.0,
        rift: None,
        rooms: &[],
        emitters: &[],
        struck: &[],
        lit: &[],
    };

    #[test]
    fn lantern_keeps_its_slot_among_many_lights_and_follows_the_facing() {
        let mut world = World::new(WorldId(1));
        for i in 0..20 {
            let id = world.spawn(Transform3D::from_translation(Vec3::new(
                i as f32 * 5.0,
                2.0,
                0.0,
            )));
            world.lights.insert(
                id,
                PointLight {
                    color: [1.0, 0.4, 0.1],
                    intensity: 3.0,
                    radius: 12.0,
                },
            );
        }
        let pid = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        world.players.insert(
            pid,
            PlayerState {
                lantern_lit: true,
                ..PlayerState::default()
            },
        );
        let ahead = lantern_position(&world, None).unwrap();
        world.players.get_mut(&pid).unwrap().yaw = std::f32::consts::PI;
        let behind = lantern_position(&world, None).unwrap();
        assert!(
            ahead.x > 0.1 && behind.x < -0.1,
            "lantern turns with the hero"
        );

        let lights = gather_lights(&world, VIEW, Some(behind));
        assert_eq!(lights.len(), MAX_LIGHTS);
        assert!(lights[0].carried);
        assert!(lights[1].pos.length() < 8.0, "nearest lights win");

        world.players.get_mut(&pid).unwrap().lantern_lit = false;
        assert!(lantern_position(&world, None).is_none());
    }

    #[test]
    fn lamps_without_current_give_no_light() {
        let mut world = World::new(WorldId(1));
        let id = world.spawn(Transform3D::from_translation(Vec3::Y * 2.0));
        world.lights.insert(
            id,
            PointLight {
                color: [1.0; 3],
                intensity: 0.0,
                radius: 6.0,
            },
        );
        let lit = |w: &World| {
            gather_lights(w, VIEW, None)
                .iter()
                .any(|l| l.intensity > 0.0)
        };
        assert!(!lit(&world));
        world.lights.get_mut(&id).unwrap().intensity = 1.0;
        assert!(lit(&world));
    }

    #[test]
    fn burnt_out_oil_gives_no_light_and_no_flames() {
        let mut world = World::new(WorldId(1));
        let pool = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        world.oil_pools.insert(
            pool,
            OilPool {
                radius: 2.0,
                ignited: true,
                burn_remaining: 8.0,
            },
        );
        let light = world.spawn(Transform3D::from_translation(Vec3::Y * 1.2));
        world.lights.insert(
            light,
            PointLight {
                color: [1.0, 0.36, 0.04],
                intensity: 2.8,
                radius: 8.5,
            },
        );
        let flames = |w: &World| {
            gather_sprites(w, VIEW, RenderFlags::default())
                .iter()
                .filter(|s| s.pos_kind[3] == 1.0)
                .count()
        };
        assert_eq!(gather_lights(&world, VIEW, None).len(), 1);
        assert!(flames(&world) >= 10);
        world.oil_pools.get_mut(&pool).unwrap().ignited = false;
        assert!(gather_lights(&world, VIEW, None).is_empty());
        assert_eq!(flames(&world), 0);
    }

    #[test]
    fn city_lamps_are_pale_and_rifts_stay_ember() {
        let mut world = World::new(WorldId(1));
        for (i, name) in ["street_lamp_light", "rift_glow_light"]
            .into_iter()
            .enumerate()
        {
            let id = world.spawn(Transform3D::from_translation(Vec3::X * i as f32));
            world.names.insert(id, uc_ecs::NameTag(name.into()));
            world.lights.insert(
                id,
                PointLight {
                    color: [1.0, 0.42, 0.08],
                    intensity: 2.0,
                    radius: 9.0,
                },
            );
        }
        let warm = |theme| {
            gather_lights(&world, FrameView { theme, ..VIEW }, None)
                .iter()
                .filter(|l| l.color[0] > l.color[2] * 1.5)
                .count()
        };
        assert_eq!(warm(WorldTheme::ModernCity), 1);
        assert_eq!(warm(WorldTheme::AncientAbyss), 2);
    }

    #[test]
    fn flicker_is_small_and_off_with_reduced_flash() {
        for i in 0..600 {
            let t = i as f32 / 60.0;
            assert!((flicker(t, 0.3, VIEW) - 1.0).abs() < 0.11);
        }
        let calm = FrameView {
            reduced_flash: true,
            ..VIEW
        };
        assert_eq!(flicker(3.3, 0.3, calm), 1.0);
    }

    #[test]
    fn a_rift_opens_on_screen_while_the_simulation_holds_its_clock() {
        let mut world = World::new(WorldId(1));
        let id = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        let mut rift = RiftPortalComponent {
            category: uc_core::RiftCategory::Wound,
            active: false,
            sealed: false,
            max_escalation: 420.0,
            radius: 2.2,
            escalation_timer: 0.0,
        };
        world.rift_portals.insert(id, rift);
        let clock = RiftClock::default().tick(&world, 10.0);
        assert!(clock.age(&rift) < 0.0);
        rift.active = true;
        world.rift_portals.insert(id, rift);
        let clock = clock.tick(&world, 10.5).tick(&world, 13.5);
        assert!((clock.age(&rift) - 3.0).abs() < 1e-4);
        // A level that starts with an open Rift does not play the opening.
        let clock = RiftClock::default().tick(&world, 1.0);
        assert!(clock.age(&rift) > STEADY_AT * 10.0);
    }
}
