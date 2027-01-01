//! Built-in characters: hero, lamplighter (the hero inside the Abyss), guards, townspeople, Tailors, medic, Drone and Stalker.
//!
//! Everything is modelled in rig space (feet at `y = 0`, looking along `+Z`, left hand on `+X`)
//! and split into rigid parts whose rounded ends overlap at the joints.

use std::f32::consts::{PI, TAU};

use uc_core::{Quat, Vec3};

use crate::MeshAsset;
use crate::rig::{CharacterRig, bone as b};
use crate::sculpt::{Mat, Sculptor, Side, ember, hash, mat, v3, wrinkle};

mod people;

/// Left, right.
const SIDES: [(usize, f32); 2] = [(0, 1.0), (1, -1.0)];

pub(crate) fn build_all() -> Vec<(MeshAsset, CharacterRig)> {
    let mut all = vec![
        hero(),
        lamplighter(),
        watchman("watchman", true),
        watchman("city_guard", false),
        tailor_captain(),
        tailor_heavy(),
        quarantine_medic(),
        drone(),
        stalker(),
    ];
    all.extend(people::build());
    all
}

/// Joint positions of a standing human. `h` scales height, `sh` and `hip` are half widths.
fn human_pivots(h: f32, sh: f32, hip: f32) -> [Vec3; b::COUNT] {
    let mut p = [v3(0.0, 1.0 * h, 0.0); b::COUNT];
    p[b::PELVIS] = v3(0.0, 0.95 * h, 0.0);
    p[b::TORSO] = v3(0.0, 1.03 * h, 0.0);
    p[b::NECK] = v3(0.0, 1.46 * h, -0.01);
    p[b::HEAD] = v3(0.0, 1.53 * h, 0.0);
    p[b::CAPE] = v3(0.0, 1.42 * h, -0.08);
    for (i, s) in SIDES {
        p[b::UPPER_ARM[i]] = v3(s * sh, 1.395 * h, -0.005);
        p[b::FOREARM[i]] = v3(s * (sh + 0.055), 1.115 * h, -0.03);
        p[b::HAND[i]] = v3(s * (sh + 0.075), 0.865 * h, 0.04);
        p[b::THIGH[i]] = v3(s * hip, 0.92 * h, 0.0);
        p[b::SHIN[i]] = v3(s * (hip + 0.015), 0.50 * h, 0.02);
        p[b::FOOT[i]] = v3(s * (hip + 0.02), 0.085, -0.02);
        p[b::PANEL_FRONT[i]] = v3(s * 0.09, 1.0 * h, 0.09);
        p[b::PANEL_BACK[i]] = v3(s * 0.09, 1.0 * h, -0.09);
        p[b::PROP[i]] = p[b::HAND[i]];
        p[b::HELD[i]] = v3(0.0, 1.0, 0.0);
    }
    p
}

/// Trouser legs tucked into tall boots.
fn legs(s: &mut Sculptor, h: f32, trouser: Mat, boot: Mat, rt: f32, rs: f32) {
    for (i, sd) in SIDES {
        let (hip, knee, ankle) = (s.p[b::THIGH[i]], s.p[b::SHIN[i]], s.p[b::FOOT[i]]);
        s.rough = 0.05;
        s.on(b::THIGH[i], trouser).limb(8, 4, &[
            [hip.x, hip.y + 0.02, 0.0, rt * 1.05, rt * 1.15],
            [hip.x + sd * 0.006, 0.72 * h, 0.012, rt * 0.95, rt * 1.05],
            [knee.x, knee.y, knee.z, rt * 0.72, rt * 0.74],
        ]);
        s.on(b::SHIN[i], trouser).limb(8, 3, &[
            [knee.x, knee.y, knee.z, rt * 0.72, rt * 0.74],
            [knee.x, 0.39 * h, 0.0, rs * 1.12, rs * 1.25],
            [knee.x, 0.29 * h, -0.01, rs * 1.0, rs * 1.1],
        ]);
        s.on(b::SHIN[i], boot).limb(8, 3, &[
            [knee.x, 0.335 * h, -0.006, rs * 1.28, rs * 1.38],
            [knee.x, 0.30 * h, -0.008, rs * 1.12, rs * 1.24],
            [ankle.x, 0.16, -0.016, rs * 0.86, rs * 0.95],
            [ankle.x, 0.08, -0.018, rs * 0.80, rs * 0.95],
        ]);
        s.rough = 0.0;
        s.on(b::FOOT[i], boot).limb(8, 4, &[
            [ankle.x, 0.052, -0.075, rs * 0.72, 0.050],
            [ankle.x, 0.060, -0.02, rs * 0.86, 0.060],
            [ankle.x + sd * 0.006, 0.048, 0.07, rs * 0.95, 0.047],
            [ankle.x + sd * 0.010, 0.034, 0.145, rs * 0.80, 0.033],
        ]);
    }
}

/// How the fingers are posed.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Open,
    Fist,
}

fn hand(s: &mut Sculptor, i: usize, m: Mat, k: f32, grip: Grip) {
    let sd = SIDES[i].1;
    let (elbow, wrist) = (s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
    let dir = (wrist - elbow).normalize();
    let inward = v3(-sd, 0.0, 0.0);
    let across = dir.cross(v3(sd, 0.0, 0.0)).normalize() * sd;
    // `across` points to the thumb side (forward when the arm hangs).
    let across = if across.z < 0.0 { -across } else { across };
    s.on(b::HAND[i], m);
    let c = wrist + dir * 0.045 * k;
    let a = wrist - dir * 0.02;
    let e = wrist + dir * 0.088 * k;
    s.limb(7, 2, &[
        [a.x, a.y, a.z, 0.021 * k, 0.026 * k],
        [c.x, c.y, c.z, 0.019 * k, 0.040 * k],
        [e.x, e.y, e.z, 0.016 * k, 0.038 * k],
    ]);
    for f in 0..4 {
        let fk = f as f32;
        let len = [0.066, 0.074, 0.070, 0.054][f] * k;
        let root = e + across * ((0.027 - 0.018 * fk) * k);
        let (mid, tip) = match grip {
            Grip::Open => (
                root + dir * len * 0.55 + inward * 0.012 * k,
                root + dir * len + inward * (0.034 + 0.004 * fk) * k,
            ),
            Grip::Fist => (
                root + dir * 0.026 * k + inward * 0.030 * k,
                root - dir * 0.018 * k + inward * 0.046 * k,
            ),
        };
        s.limb(5, 2, &[
            [root.x, root.y, root.z, 0.0105 * k, 0.0105 * k],
            [mid.x, mid.y, mid.z, 0.0100 * k, 0.0100 * k],
            [tip.x, tip.y, tip.z, 0.0070 * k, 0.0070 * k],
        ]);
    }
    let t0 = wrist + dir * 0.022 * k + across * 0.030 * k;
    let t1 = t0 + dir * 0.034 * k + across * 0.026 * k + inward * 0.012 * k;
    let t2 = match grip {
        Grip::Open => t1 + dir * 0.034 * k + inward * 0.010 * k,
        Grip::Fist => t1 + dir * 0.022 * k - across * 0.026 * k + inward * 0.030 * k,
    };
    s.limb(5, 2, &[
        [t0.x, t0.y, t0.z, 0.0135 * k, 0.0135 * k],
        [t1.x, t1.y, t1.z, 0.0115 * k, 0.0115 * k],
        [t2.x, t2.y, t2.z, 0.0080 * k, 0.0080 * k],
    ]);
}

/// Sleeves from shoulder to a flared cuff.
fn arms(s: &mut Sculptor, upper: Mat, fore: Mat, ru: f32, rf: f32, cuff: f32) {
    for (i, sd) in SIDES {
        let (sh, el, wr) = (s.p[b::UPPER_ARM[i]], s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
        s.rough = 0.05;
        s.on(b::UPPER_ARM[i], upper).limb(8, 3, &[
            [sh.x - sd * 0.012, sh.y + 0.012, sh.z, ru * 1.12, ru * 1.2],
            [(sh.x + el.x) * 0.5, (sh.y + el.y) * 0.5, sh.z - 0.008, ru, ru * 1.08],
            [el.x, el.y, el.z, ru * 0.84, ru * 0.9],
        ]);
        let m = el.lerp(wr, 0.45);
        let e = el.lerp(wr, 0.93);
        s.on(b::FOREARM[i], fore).limb(8, 3, &[
            [el.x, el.y, el.z, ru * 0.84, ru * 0.9],
            [m.x, m.y, m.z, rf * 1.05, rf * 1.12],
            [e.x, e.y, e.z, rf * cuff, rf * cuff * 1.08],
        ]);
        s.rough = 0.0;
    }
}

/// What sits around the eyes.
#[derive(Clone, Copy)]
struct Face {
    skin: Mat,
    dark: Mat,
    /// Half size of each eye shadow; large values join into a mask of shade.
    shade: [f32; 2],
    /// Hollow cheeks for thin or old people.
    gaunt: f32,
    width: f32,
}

/// Surface of the face and skull in direction `d` from the middle of the head.
fn skull(width: f32, gaunt: f32, d: Vec3) -> Vec3 {
    let bump = |at: Vec3, tight: f32| (-(d - at.normalize()).length_squared() * tight).exp();
    let low = (-d.y).max(0.0);
    let mut p = v3(
        d.x * 0.080 * width * (1.0 - 0.40 * low * low),
        d.y * if d.y > 0.0 { 0.112 } else { 0.122 },
        d.z * if d.z > 0.0 { 0.092 } else { 0.102 },
    );
    // Jaw and chin forward, brow ridge, bridge of the nose, sunken eyes and cheeks.
    p.z += 0.022 * low * (d.z * 0.5 + 0.5);
    p.z += 0.012 * bump(v3(0.0, 0.28, 1.0), 9.0);
    p.z += 0.012 * bump(v3(0.0, -0.10, 1.0), 45.0);
    for e in [-1.0, 1.0] {
        p.z -= 0.016 * bump(v3(0.40 * e, 0.10, 0.9), 26.0);
        p -= v3(0.014 * e, 0.0, 0.010) * gaunt * bump(v3(0.62 * e, -0.42, 0.66), 12.0);
    }
    p
}

/// How far the front of the face stands out at this place, measured from the middle of the head.
fn face_front(width: f32, x: f32, y: f32) -> f32 {
    let mut d = v3(x / 0.080, y / 0.115, 1.0);
    for _ in 0..8 {
        let off = skull(width, 0.0, d.normalize());
        d = d.normalize();
        d += v3((x - off.x) / 0.080, (y - off.y) / 0.115, 0.0);
        d.z = d.z.max(0.05);
    }
    skull(width, 0.0, d.normalize()).z
}

fn head(s: &mut Sculptor, f: Face, h: f32) {
    let (neck, piv) = (s.p[b::NECK], s.p[b::HEAD]);
    let w = f.width;
    s.on(b::NECK, f.skin).limb(7, 1, &[
        [0.0, neck.y - 0.05, neck.z, 0.052 * w, 0.056 * w],
        [0.0, piv.y + 0.03, piv.z + 0.008, 0.048 * w, 0.052 * w],
    ]);
    let c = v3(0.0, 1.645 * h, 0.022);
    s.on(b::HEAD, f.skin).blob(14, 12, |d| c + skull(w, f.gaunt, d));
    // A nose of its own, so that it throws a shadow and shows from the side.
    let (top, tip) = (face_front(w, 0.0, 0.016), face_front(w, 0.0, -0.026));
    s.limb(6, 3, &[
        [0.0, c.y + 0.018, c.z + top - 0.010, 0.0075, 0.010],
        [0.0, c.y - 0.006, c.z + tip - 0.002, 0.0090, 0.012],
        [0.0, c.y - 0.026, c.z + tip + 0.006, 0.0140, 0.013],
    ]);
    for e in [-1.0, 1.0] {
        s.on(b::HEAD, f.skin).ball(6, 4, c + v3(0.082 * w * e, -0.008, -0.008), v3(0.012, 0.030, 0.018), Quat::IDENTITY);
        let eye = c + v3(0.031 * w * e, 0.014, 0.078);
        if f.shade[1] > 0.012 {
            // Deep in the shade of a hood: only dark hollows.
            s.on(b::HEAD, f.dark).ball(
                7,
                4,
                eye + v3(0.0, f.shade[1] * 0.3, 0.0),
                v3(f.shade[0], f.shade[1], 0.013 + f.shade[1] * 0.25),
                Quat::from_rotation_y(0.35 * e),
            );
            continue;
        }
        let out = Quat::from_rotation_y(0.32 * e);
        s.on(b::HEAD, mat("eye_white", 0.74, 40)).ball(8, 4, eye, v3(0.0165, 0.0105, 0.0125), out);
        // Lash line and the shadow under the eye keep the ink look.
        s.on(b::HEAD, f.dark).ball(8, 3, eye + v3(0.001 * e, 0.0098, 0.0015), v3(0.0195, 0.0034, 0.0125), out);
        s.ball(6, 3, eye + v3(0.0, -0.0110, 0.0005), v3(0.0145, 0.0014, 0.0110), out);
        s.on(b::EYES, mat("iris", 0.05, 41)).ball(7, 4, eye + v3(0.0008 * e, 0.0, 0.0096), v3(0.0066, 0.0078, 0.0042), out);
        s.on(b::LIDS, mat("lid", f.skin.color[0] * 0.80, 42)).ball(8, 5, eye, v3(0.0180, 0.0122, 0.0152), out);
        // Lashes ride on the edge of the lid, so a closed eye is a dark line.
        s.on(b::LIDS, f.dark).ball(8, 3, eye + v3(0.0, -0.0098, 0.0024), v3(0.0165, 0.0026, 0.0135), out);
    }
    s.p[b::EYES] = c;
    s.p[b::BROWS] = c;
    s.p[b::LIDS] = c + v3(0.0, 0.014 + 0.0122, 0.078);
    s.p[b::MOUTH] = c + v3(0.0, -0.060, 0.093);
    // Lips follow the curve of the jaw and stay flat against it when they open.
    s.on(b::MOUTH, f.dark).grid(6, 2, false, Side::Cloth(0.003), |u, v| {
        let (x, t) = ((u - 0.5) * 0.040, v * 2.0 - 1.0);
        let thin = (1.0 - (2.0 * u - 1.0).powi(4)).max(0.25);
        let y = -0.062 + 0.0030 * (2.0 * u - 1.0).powi(2) - 0.0026 * t * thin;
        c + v3(x, y, face_front(w, x, -0.062) + 0.0022)
    });
}

/// Sheet of hanging cloth measured around the body. Angles run from the front to the left.
struct Skirt {
    top: f32,
    hem: f32,
    waist: [f32; 2],
    flare: [f32; 2],
    /// Fraction of the length that tears can remove.
    tatter: f32,
    folds: f32,
    seed: u32,
}

impl Skirt {
    fn point(&self, a: f32, v: f32, cut: f32) -> Vec3 {
        let v = v * (1.0 - cut);
        let e = v.powf(0.8);
        let fold = 1.0 + 0.07 * v * (a * self.folds + self.seed as f32).sin();
        let rx = (self.waist[0] + (self.flare[0] - self.waist[0]) * e) * fold;
        let rz = (self.waist[1] + (self.flare[1] - self.waist[1]) * e) * fold;
        v3(a.sin() * rx, self.top + (self.hem - self.top) * v, a.cos() * rz)
    }

    fn sheet(&self, s: &mut Sculptor, from: f32, to: f32, cols: usize) {
        let seed = self.seed + (from * 40.0).abs() as u32;
        s.grid(cols, 5, false, Side::Cloth(0.014), |u, v| {
            let i = (u * cols as f32).round() as i32;
            let deep = if i % 2 == 0 { 0.25 } else { 1.0 };
            let cut = self.tatter * hash(i, seed) * deep;
            self.point(from + (to - from) * u, v, cut * v)
        });
    }

    /// Four overlapping coat panels that follow the legs.
    fn panels(&self, s: &mut Sculptor, m: Mat, front_gap: f32) {
        for (i, sd) in SIDES {
            s.on(b::PANEL_FRONT[i], m);
            self.sheet(s, sd * front_gap, sd * 1.72, 10);
            s.on(b::PANEL_BACK[i], m);
            self.sheet(s, sd * 1.50, sd * (PI + 0.05), 10);
        }
    }
}

/// Dashed seam from a list of points, a little proud of the cloth.
fn stitches(s: &mut Sculptor, points: &[Vec3], half: Vec3) {
    for (k, w) in points.windows(2).enumerate() {
        let dir = (w[1] - w[0]).normalize_or(Vec3::X);
        let tilt = if k % 2 == 0 { 0.55 } else { -0.55 };
        let normal = v3(w[0].x, 0.0, w[0].z).normalize_or(Vec3::Z);
        let rot = Quat::from_axis_angle(normal, tilt) * Quat::from_rotation_arc(Vec3::X, dir);
        s.cuboid((w[0] + w[1]) * 0.5, half, rot);
    }
}

/// Points along `f` for [`stitches`].
fn seam(n: usize, f: impl Fn(f32) -> Vec3) -> Vec<Vec3> {
    (0..=n).map(|i| f(i as f32 / n as f32)).collect()
}

/// The hero's build, with room in both fists for a tool and a lantern.
fn hero_pivots() -> [Vec3; b::COUNT] {
    let mut p = human_pivots(1.0, 0.185, 0.095);
    for (i, sd) in SIDES {
        let d = (p[b::HAND[i]] - p[b::FOREARM[i]]).normalize();
        p[b::PROP[i]] = p[b::HAND[i]] + d * 0.09 - v3(sd * 0.028, 0.0, 0.0);
    }
    // Hair turns a little about the crown.
    p[b::JAW[1]] = v3(0.0, 1.70, 0.0);
    p
}

/// Whether hair grows in this direction from the centre of the skull.
fn hairy(d: Vec3) -> bool {
    let t = ((0.45 - d.z) / 0.9).clamp(0.0, 1.0);
    d.y > 0.45 - 1.05 * t
}

/// Cap of hair with separate locks: `count` of them, `len` long, falling along `comb`.
#[allow(clippy::too_many_arguments)]
fn hair(s: &mut Sculptor, bone: usize, m: Mat, c: Vec3, r: Vec3, count: i32, len: f32, comb: Vec3) {
    s.on(bone, m).blob(14, 10, |d| {
        let k = if hairy(d) { 1.0 + 0.04 * (d.x * 19.0 + d.y * 13.0).sin() } else { 0.78 };
        c + d * r * k
    });
    for k in 0..count {
        let y = 1.0 - 2.0 * (k as f32 + 0.5) / count as f32;
        let a = k as f32 * 2.399_963;
        let ring = (1.0 - y * y).sqrt();
        let d = v3(a.sin() * ring, y, a.cos() * ring);
        if !hairy(d - Vec3::Y * 0.06) {
            continue;
        }
        // Locks lie along the skull, each a little out of line, and only the tips lift.
        let stray = v3(hash(k, 61) - 0.5, hash(k, 62) - 0.5, hash(k, 63) - 0.5);
        let flow = comb + stray * 1.05;
        let flow = (flow - d * flow.dot(d)).normalize_or(Vec3::X);
        let l = len * (0.7 + 0.6 * hash(k, 64));
        let base = c + d * r * 0.86;
        let mid = base + d * (0.10 * r + Vec3::splat(0.14 * l)) + flow * 0.55 * l;
        let tip = mid + flow * 0.60 * l + d * (0.30 * hash(k, 65) - 0.17) * l;
        s.spike(base, mid, tip, r.x * 0.27);
    }
}

/// Loose trouser legs that fall over heavy laced boots.
fn street_legs(s: &mut Sculptor, h: f32, trouser: Mat, boot: Mat, rt: f32, rs: f32) {
    for (i, sd) in SIDES {
        let (hip, knee, ankle) = (s.p[b::THIGH[i]], s.p[b::SHIN[i]], s.p[b::FOOT[i]]);
        s.rough = 0.06;
        s.on(b::THIGH[i], trouser).limb(8, 4, &[
            [hip.x, hip.y + 0.02, 0.0, rt * 1.05, rt * 1.15],
            [hip.x + sd * 0.006, 0.72 * h, 0.012, rt * 0.97, rt * 1.07],
            [knee.x, knee.y, knee.z, rt * 0.80, rt * 0.82],
        ]);
        s.on(b::SHIN[i], trouser).limb(8, 5, &[
            [knee.x, knee.y, knee.z, rt * 0.80, rt * 0.82],
            [knee.x, 0.36 * h, 0.0, rs * 1.24, rs * 1.32],
            [ankle.x, 0.23, -0.012, rs * 1.16, rs * 1.24],
            [ankle.x, 0.165, -0.014, rs * 1.34, rs * 1.42],
        ]);
        s.rough = 0.0;
        s.on(b::FOOT[i], boot).limb(8, 2, &[
            [ankle.x, 0.050, -0.018, rs * 0.95, rs * 1.10],
            [ankle.x, 0.155, -0.018, rs * 0.92, rs * 1.02],
        ]);
        s.limb(8, 4, &[
            [ankle.x, 0.052, -0.070, rs * 0.80, 0.050],
            [ankle.x, 0.062, -0.01, rs * 0.92, 0.060],
            [ankle.x + sd * 0.006, 0.054, 0.075, rs * 1.02, 0.050],
            [ankle.x + sd * 0.010, 0.046, 0.140, rs * 0.94, 0.042],
        ]);
        // Thick rubber sole.
        s.cuboid(v3(ankle.x + sd * 0.004, 0.013, 0.035), v3(rs * 0.92, 0.013, 0.135), Quat::IDENTITY);
    }
}

fn lamplighter() -> (MeshAsset, CharacterRig) {
    let mut s = Sculptor::new("lamplighter", hero_pivots());
    model_lamplighter(&mut s);
    s.finish(true)
}

/// Lantern hanging from the right fist.
fn lantern(s: &mut Sculptor, brass: Mat) {
    let g = s.p[b::PROP[1]];
    s.on(b::PROP[1], brass);
    s.band(8, 0.010, |a| g + v3(0.0, a.cos() * 0.036 - 0.034, a.sin() * 0.040));
    s.limb(8, 2, &[
        [g.x, g.y - 0.068, g.z, 0.014, 0.014],
        [g.x, g.y - 0.082, g.z, 0.030, 0.030],
        [g.x, g.y - 0.100, g.z, 0.054, 0.054],
    ]);
    s.limb(8, 1, &[
        [g.x, g.y - 0.232, g.z, 0.048, 0.048],
        [g.x, g.y - 0.250, g.z, 0.054, 0.054],
    ]);
    for k in 0..4 {
        let a = PI * 0.25 + k as f32 * PI * 0.5;
        let o = v3(a.sin() * 0.044, 0.0, a.cos() * 0.044);
        s.rod(g + o - Vec3::Y * 0.104, g + o - Vec3::Y * 0.232, 0.0055, 0.0055);
    }
    s.on(b::PROP[1], ember("lantern_flame", 1.15, 11));
    s.ball(8, 5, g - Vec3::Y * 0.166, v3(0.031, 0.052, 0.031), Quat::IDENTITY);
}

fn hero() -> (MeshAsset, CharacterRig) {
    let mut s = Sculptor::new("hero", hero_pivots());
    model_hero(&mut s);
    s.finish(true)
}

fn model_hero(s: &mut Sculptor) {
    let coat = mat("coat", 0.33, 1);
    let collar = mat("collar", 0.27, 2);
    let patch = mat("patch", 0.52, 4);
    let leather = mat("leather", 0.14, 5);
    let trouser = mat("trousers", 0.22, 6);
    let boot = mat("boots", 0.12, 7);
    let skin = mat("skin", 0.56, 8);
    let shade = mat("shade", 0.05, 9);
    let brass = mat("brass", 0.50, 10);
    let steel = mat("steel", 0.60, 12);
    let pack = mat("pack", 0.23, 13);
    let dark_hair = mat("hair", 0.085, 14);

    street_legs(s, 1.0, trouser, boot, 0.088, 0.056);
    s.on(b::PELVIS, trouser).limb(9, 2, &[
        [0.0, 0.86, 0.0, 0.13, 0.10],
        [0.0, 0.95, 0.0, 0.160, 0.115],
        [0.0, 1.05, 0.0, 0.150, 0.110],
    ]);

    // Field coat: body, sleeves with turned-back cuffs, shoulder tabs.
    s.rough = 0.025;
    s.on(b::TORSO, coat).limb(14, 7, &[
        [0.0, 0.985, 0.0, 0.172, 0.128],
        [0.0, 1.06, 0.0, 0.162, 0.122],
        [0.0, 1.20, 0.005, 0.184, 0.134],
        [0.0, 1.34, -0.005, 0.202, 0.132],
        [0.0, 1.43, -0.012, 0.150, 0.098],
        [0.0, 1.48, -0.01, 0.075, 0.070],
    ]);
    s.rough = 0.0;
    arms(s, coat, coat, 0.064, 0.048, 1.15);
    for (i, sd) in SIDES {
        let (e, w) = (s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
        let (a, c) = (e.lerp(w, 0.70), e.lerp(w, 0.92));
        s.on(b::FOREARM[i], coat).limb(8, 1, &[
            [a.x, a.y, a.z, 0.057, 0.061],
            [c.x, c.y, c.z, 0.062, 0.066],
        ]);
        s.on(b::TORSO, collar).cuboid(v3(sd * 0.128, 1.449, -0.008), v3(0.048, 0.007, 0.022), Quat::from_rotation_z(-0.42 * sd));
        hand(s, i, skin, 1.0, Grip::Fist);
    }
    let skirt = Skirt {
        top: 1.02,
        hem: 0.36,
        waist: [0.174, 0.132],
        flare: [0.262, 0.222],
        tatter: 0.09,
        folds: 6.0,
        seed: 3,
    };
    skirt.panels(s, coat, 0.32);
    // Repairs, and flapped pockets of the coat's own cloth.
    let sew = |s: &mut Sculptor, bone: usize, m: Mat, a: [f32; 2], v: [f32; 2]| {
        s.on(bone, m).grid(3, 3, false, Side::Cloth(0.012), |u, w| {
            let q = skirt.point(a[0] + (a[1] - a[0]) * u, v[0] + (v[1] - v[0]) * w, 0.0);
            q + v3(q.x, 0.0, q.z).normalize() * 0.012
        });
    };
    sew(s, b::PANEL_BACK[1], patch, [-2.75, -2.15], [0.44, 0.70]);
    sew(s, b::PANEL_FRONT[0], patch, [0.62, 1.05], [0.62, 0.84]);
    for (i, sd) in SIDES {
        sew(s, b::PANEL_FRONT[i], coat, [0.62 * sd, 1.25 * sd], [0.20, 0.44]);
        sew(s, b::PANEL_FRONT[i], coat, [0.58 * sd, 1.29 * sd], [0.17, 0.25]);
    }

    // Open neck: pale shirt, wide lapels, and a turned-up collar that frames the hair behind.
    let chest = |a: f32, y: f32, out: f32| {
        let k = ((y - 1.33) / 0.13).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        v3(a.sin() * (0.200 - 0.110 * k + out), y, a.cos() * (0.134 - 0.052 * k + out) - 0.003)
    };
    s.on(b::TORSO, patch).grid(4, 4, false, Side::Cloth(0.006), |u, v| {
        chest((u - 0.5) * 0.95 * (1.0 - v).powf(0.8), 1.475 - 0.205 * v, 0.004)
    });
    for sd in [-1.0_f32, 1.0] {
        s.on(b::TORSO, collar).grid(3, 5, false, Side::Cloth(0.012), |u, v| {
            let inner = 0.46 * (1.0 - v).powf(0.8);
            let wide = 0.52 * (1.0 - v * 0.85) * if v < 0.35 { 0.75 + 0.7 * v } else { 1.0 };
            chest(sd * (inner + wide * u), 1.468 - 0.235 * v - 0.012 * u, 0.012 + 0.008 * u)
        });
    }
    s.on(b::TORSO, collar).grid(16, 4, false, Side::Cloth(0.012), |u, v| {
        let a = 0.55 + (TAU - 1.10) * u;
        let back = 0.5 - 0.5 * a.cos();
        // Up from the neckline, over, and down the outside.
        let rise = [0.0_f32, 0.055, 0.082, 0.060, 0.012][(v * 4.0).round() as usize];
        let out = [0.0_f32, 0.006, 0.020, 0.036, 0.052][(v * 4.0).round() as usize];
        let wear = 0.004 * (a * 7.0).sin();
        v3(
            a.sin() * (0.082 + out * 1.15),
            1.452 + rise * (0.80 + 0.45 * back) + wear,
            a.cos() * (0.078 + out) - 0.014,
        )
    });
    // Chest patch and buttons.
    s.on(b::TORSO, patch).grid(3, 3, false, Side::Cloth(0.010), |u, v| {
        chest(-0.62 - 0.55 * u, 1.215 - 0.105 * v + 0.012 * u, 0.006)
    });
    s.on(b::TORSO, leather);
    for y in [1.205, 1.125] {
        s.ball(6, 3, chest(0.10, y, 0.002), v3(0.010, 0.010, 0.005), Quat::IDENTITY);
    }

    // Belt with a buckle, strap across the chest and the notebook hanging from it.
    s.band(16, 0.046, |a| v3(a.sin() * 0.184, 1.025, a.cos() * 0.140));
    s.cuboid(v3(0.0, 1.025, 0.142), v3(0.026, 0.028, 0.006), Quat::IDENTITY);
    s.grid(20, 1, true, Side::Cloth(0.006), |u, v| {
        let a = u * TAU;
        chest(a, 1.215 - 0.205 * a.sin(), 0.010) + Vec3::Y * ((v - 0.5) * 0.036)
    });
    let book = Quat::from_rotation_y(0.95) * Quat::from_rotation_z(0.08);
    let at = v3(0.176, 0.925, 0.118);
    for e in [-1.0_f32, 1.0] {
        s.cuboid(at + book * v3(0.0, 0.0, 0.019 * e), v3(0.054, 0.076, 0.004), book);
    }
    s.cuboid(at + book * v3(-0.052, 0.0, 0.0), v3(0.004, 0.076, 0.020), book);
    s.cuboid(at + book * v3(0.030, 0.0, 0.0), v3(0.006, 0.079, 0.025), book);
    s.on(b::TORSO, patch).cuboid(at, v3(0.049, 0.071, 0.016), book);

    // Small roll-top backpack.
    let soft = |d: Vec3, c: Vec3, r: Vec3| {
        let q = v3(d.x, d.y, d.z).abs().max_element().max(1e-3);
        c + d.lerp(d / q, 0.62) * r
    };
    s.on(b::CAPE, pack);
    s.blob(14, 9, |d| soft(d, v3(0.0, 1.235, -0.208), v3(0.122, 0.150, 0.070)));
    s.blob(12, 7, |d| soft(d, v3(0.0, 1.165, -0.276), v3(0.092, 0.066, 0.030)));
    s.blob(9, 9, |d| soft(v3(d.y, d.z, d.x), v3(0.0, 1.396, -0.206), v3(0.138, 0.043, 0.046)));
    s.on(b::CAPE, leather);
    for x in [-0.054_f32, 0.054] {
        s.limb(6, 7, &[
            [x, 1.436, -0.180, 0.011, 0.005],
            [x, 1.438, -0.232, 0.011, 0.005],
            [x, 1.370, -0.268, 0.011, 0.005],
            [x, 1.270, -0.284, 0.011, 0.005],
            [x, 1.190, -0.307, 0.011, 0.005],
            [x, 1.110, -0.296, 0.011, 0.005],
        ]);
        s.cuboid(v3(x, 1.300, -0.283), v3(0.017, 0.013, 0.006), Quat::IDENTITY);
    }
    s.on(b::TORSO, leather);
    for (_, sd) in SIDES {
        s.limb(6, 9, &[
            [sd * 0.098, 1.330, -0.150, 0.019, 0.006],
            [sd * 0.100, 1.448, -0.085, 0.019, 0.006],
            [sd * 0.104, 1.462, 0.010, 0.019, 0.006],
            [sd * 0.116, 1.360, 0.122, 0.019, 0.006],
            [sd * 0.134, 1.230, 0.118, 0.016, 0.006],
            [sd * 0.180, 1.150, 0.020, 0.013, 0.007],
            [sd * 0.130, 1.120, -0.125, 0.012, 0.006],
        ]);
    }

    head(s, Face { skin, dark: shade, shade: [0.019, 0.008], gaunt: 0.9, width: 0.97 }, 1.0);
    let c = v3(0.0, 1.645, 0.022);
    for e in [-1.0_f32, 1.0] {
        s.on(b::BROWS, shade).ball(6, 3, c + v3(0.032 * e, 0.035, 0.092), v3(0.022, 0.0050, 0.009), Quat::from_rotation_z(0.10 * e));
    }
    hair(s, b::JAW[1], dark_hair, c + v3(0.0, 0.004, -0.006), v3(0.092, 0.124, 0.114), 60, 0.080, v3(0.25, -0.75, -0.35));
    // Fringe falling over the brow.
    for (k, x) in [-0.052_f32, -0.026, 0.002, 0.030, 0.054].into_iter().enumerate() {
        let k = k as i32;
        let o = c + v3(x, 0.098 - 5.0 * x * x, 0.070);
        let drop = 0.050 + 0.028 * hash(k, 71);
        s.spike(o, o + v3(0.010, -0.004, 0.036), o + v3(0.022, -drop, 0.034), 0.024);
    }

    people::cup(s);
    people::broom(s);
    oil_can(s);
    lantern(s, brass);
    // Machete with a taped grip in the left fist.
    let g = s.p[b::PROP[0]];
    s.on(b::PROP[0], leather).rod(g + v3(0.0, 0.01, -0.07), g + v3(0.0, -0.003, 0.075), 0.015, 0.014);
    s.cuboid(g + v3(0.0, -0.004, 0.082), v3(0.010, 0.026, 0.006), Quat::IDENTITY);
    s.on(b::PROP[0], steel).grid(3, 5, false, Side::Cloth(0.010), |u, v| {
        let width = 0.034 + 0.020 * v;
        let clip = ((v - 0.80) / 0.20).max(0.0);
        g + v3(0.0, 0.012 - 0.030 * clip - u * (width - 0.022 * clip), 0.085 + 0.335 * v - 0.012 * u * clip)
    });
}

fn model_lamplighter(s: &mut Sculptor) {
    let coat = mat("coat", 0.36, 1);
    let hood = mat("hood", 0.24, 3);
    let patch = mat("patch", 0.52, 4);
    let leather = mat("leather", 0.15, 5);
    let trouser = mat("trousers", 0.21, 6);
    let boot = mat("boots", 0.13, 7);
    let skin = mat("skin", 0.66, 8);
    let shade = mat("shade", 0.03, 9);
    let brass = mat("brass", 0.50, 10);
    let steel = mat("steel", 0.62, 12);


    legs(s, 1.0, trouser, boot, 0.088, 0.056);
    s.on(b::PELVIS, trouser).limb(9, 2, &[
        [0.0, 0.86, 0.0, 0.13, 0.10],
        [0.0, 0.95, 0.0, 0.160, 0.115],
        [0.0, 1.05, 0.0, 0.150, 0.110],
    ]);

    // Coat body.
    s.rough = 0.025;
    s.on(b::TORSO, coat).limb(14, 7, &[
        [0.0, 0.985, 0.0, 0.172, 0.128],
        [0.0, 1.06, 0.0, 0.160, 0.120],
        [0.0, 1.20, 0.005, 0.182, 0.132],
        [0.0, 1.34, -0.005, 0.198, 0.130],
        [0.0, 1.43, -0.012, 0.140, 0.095],
        [0.0, 1.48, -0.01, 0.075, 0.070],
    ]);
    s.rough = 0.0;
    arms(s, coat, coat, 0.062, 0.046, 1.35);
    hand(s, 0, skin, 1.0, Grip::Fist);
    hand(s, 1, skin, 1.0, Grip::Fist);

    // Long patched skirts.
    let skirt = Skirt {
        top: 1.02,
        hem: 0.33,
        waist: [0.172, 0.130],
        flare: [0.275, 0.235],
        tatter: 0.22,
        folds: 7.0,
        seed: 3,
    };
    skirt.panels(s, coat, 0.10);
    let sew = |s: &mut Sculptor, bone: usize, a: [f32; 2], v: [f32; 2]| {
        s.on(bone, patch).grid(3, 3, false, Side::Cloth(0.010), |u, w| {
            let q = skirt.point(a[0] + (a[1] - a[0]) * u, v[0] + (v[1] - v[0]) * w, 0.0);
            q + v3(q.x, 0.0, q.z).normalize() * 0.010
        });
    };
    sew(s, b::PANEL_BACK[1], [-2.75, -2.15], [0.34, 0.62]);
    sew(s, b::PANEL_FRONT[0], [0.55, 1.05], [0.45, 0.72]);

    // Belt, strap, satchel and buckle.
    s.on(b::TORSO, leather);
    s.band(16, 0.052, |a| v3(a.sin() * 0.182, 1.025, a.cos() * 0.138));
    s.band(18, 0.034, |a| {
        let y = 1.235 + 0.20 * a.sin();
        let up = ((y - 1.33) / 0.11).max(0.0);
        v3(a.sin() * (0.200 - 0.055 * up), y, a.cos() * (0.146 - 0.022 * up) - 0.003)
    });
    s.cuboid(v3(-0.185, 0.955, -0.055), v3(0.038, 0.075, 0.065), Quat::from_rotation_z(-0.10));
    s.cuboid(v3(-0.200, 1.005, -0.055), v3(0.034, 0.030, 0.069), Quat::from_rotation_z(-0.10));

    // Shoulder mantle and deep hood.
    s.on(b::TORSO, hood).grid(18, 4, true, Side::Cloth(0.014), |u, v| {
        let a = u * TAU;
        let i = (u * 18.0).round() as i32 % 18;
        let cut = if i % 2 == 0 { 0.0 } else { 0.055 * hash(i, 11) };
        let e = (v * PI * 0.5).sin();
        let ripple = 1.0 + 0.04 * v * (a * 6.0).sin();
        v3(
            a.sin() * (0.085 + 0.170 * e) * ripple,
            1.505 - 0.225 * v * v - 0.03 * v + cut * v,
            a.cos() * (0.085 + 0.082 * e) * ripple - 0.008,
        )
    });
    // The mantle's cloth lies over the upper arms and goes with them.
    for (i, sd) in SIDES {
        let (sh, el) = (s.p[b::UPPER_ARM[i]], s.p[b::FOREARM[i]]);
        let at = |t: f32| sh.lerp(el, t) - Vec3::X * sd * 0.008;
        let (a, m, z) = (at(-0.10), at(0.18), at(0.46));
        s.on(b::UPPER_ARM[i], hood).limb(9, 3, &[
            [a.x, a.y, a.z, 0.070, 0.076],
            [m.x, m.y, m.z, 0.078, 0.086],
            [z.x, z.y, z.z, 0.080, 0.088],
        ]);
    }
    head(s, Face { skin, dark: shade, shade: [0.026, 0.016], gaunt: 0.6, width: 0.97 }, 1.0);
    // Everything above the nose is lost in the shadow of the hood.
    s.on(b::HEAD, shade).ball(12, 6, v3(0.0, 1.702, 0.050), v3(0.086, 0.066, 0.068), Quat::from_rotation_x(0.12));
    s.on(b::HEAD, shade).grid(12, 3, true, Side::Out, |u, v| {
        // Darkness between the face and the cloth.
        let a = u * TAU;
        let r = 1.0 - 0.10 * v;
        v3(a.sin() * 0.101 * r, 1.652 + a.cos() * 0.125 * r, 0.060 - 0.06 * v)
    });
    s.on(b::HEAD, hood).grid(16, 8, true, Side::Cloth(0.012), |u, v| {
        let a = u * TAU;
        let (sx, cy) = (a.sin(), a.cos());
        // Rings run from the face opening to a drooping point at the back.
        let t = ((v - 0.25) / 0.75).max(0.0);
        let r = (1.0 - t.powf(2.2)).max(0.0).powf(0.62) * (1.0 + 0.06 * (v * PI).sin() + 0.030 * v * (a * 5.0 + v * 5.0).sin());
        let peak = cy.max(0.0);
        let chin = (-cy).max(0.0);
        v3(
            sx * (0.114 + 0.012 * chin) * r * (1.0 - 0.16 * peak * (1.0 - v)),
            1.652 + cy * 0.142 * r - 0.105 * v * v * v - 0.012 * chin * r,
            0.094 + 0.044 * peak * (1.0 - v).powi(2) - 0.03 * chin * (1.0 - v) - 0.285 * v,
        )
    });
    // Folds of the cowl around the neck.
    s.on(b::TORSO, hood).grid(14, 6, true, Side::Out, |u, v| {
        let (a, c) = (u * TAU, v * TAU);
        let t = 0.036 + 0.006 * (a * 4.0 + 0.8).sin();
        let ring = 0.088 + t * c.cos();
        v3(a.sin() * ring * 1.12, 1.492 - 0.020 * a.cos() + t * 0.9 * c.sin(), a.cos() * ring - 0.012)
    });

    lantern(s, brass);

    // Billhook in the left fist, blade forward.
    let g = s.p[b::PROP[0]];
    s.on(b::PROP[0], leather).rod(g + v3(0.0, 0.01, -0.07), g + v3(0.0, -0.005, 0.10), 0.014, 0.013);
    s.on(b::PROP[0], steel).grid(4, 5, false, Side::Cloth(0.012), |u, v| {
        // Straight spine, belly, and a hooked beak.
        let z = 0.10 + 0.27 * v;
        let spine = 0.012 - 0.045 * (v - 0.55).max(0.0) * 3.0;
        let width = 0.034 + 0.040 * (v * PI * 0.8).sin() + 0.045 * (v - 0.72).max(0.0) * 3.0;
        g + v3(0.0, spine - u * width, z)
    });
}

/// Guard in a padded vest. The gate watch carries a rifle; street patrols only a baton.
fn watchman(name: &'static str, armed: bool) -> (MeshAsset, CharacterRig) {
    let jacket = mat("jacket", 0.31, 1);
    let vest = mat("vest", 0.20, 2);
    let gear = mat("gear", 0.10, 3);
    let trouser = mat("cargo_trousers", 0.26, 4);
    let boot = mat("boots", 0.11, 5);
    let skin = mat("skin", 0.62, 6);
    let shade = mat("shade", 0.05, 7);
    let helmet = mat("helmet", 0.40, 8);
    let strip = mat("reflective", 0.90, 9);
    let steel = mat("gun_steel", 0.15, 10);

    let mut p = human_pivots(0.985, 0.200, 0.10);
    // The rifle hangs across the chest and moves with it.
    p[b::PROP[1]] = p[b::TORSO];
    let mut s = Sculptor::new(name, p);
    street_legs(&mut s, 0.985, trouser, boot, 0.094, 0.060);
    for (i, sd) in SIDES {
        // Cargo pocket and knee pad.
        s.on(b::THIGH[i], trouser).cuboid(v3(sd * 0.196, 0.665, 0.008), v3(0.020, 0.078, 0.062), Quat::from_rotation_z(0.02 * sd));
        s.cuboid(v3(sd * 0.200, 0.733, 0.008), v3(0.022, 0.020, 0.066), Quat::from_rotation_z(0.02 * sd));
        let k = p[b::SHIN[i]];
        s.on(b::SHIN[i], gear).ball(8, 5, k + v3(0.0, -0.012, 0.050), v3(0.054, 0.072, 0.034), Quat::IDENTITY);
    }
    s.on(b::PELVIS, trouser).limb(9, 2, &[
        [0.0, 0.85, 0.0, 0.140, 0.110],
        [0.0, 0.94, 0.0, 0.170, 0.124],
        [0.0, 1.03, 0.0, 0.162, 0.118],
    ]);
    // Short work jacket with a stand-up collar.
    s.rough = 0.03;
    s.on(b::TORSO, jacket).limb(14, 6, &[
        [0.0, 0.945, 0.0, 0.186, 0.142],
        [0.0, 1.06, 0.004, 0.176, 0.134],
        [0.0, 1.20, 0.006, 0.190, 0.138],
        [0.0, 1.33, -0.002, 0.202, 0.132],
        [0.0, 1.415, -0.01, 0.150, 0.10],
        [0.0, 1.46, -0.01, 0.085, 0.078],
    ]);
    s.rough = 0.0;
    s.on(b::TORSO, jacket).grid(14, 2, true, Side::Cloth(0.014), |u, v| {
        let a = u * TAU;
        v3(a.sin() * (0.090 + 0.008 * v), 1.425 + 0.075 * v - 0.016 * a.cos(), a.cos() * (0.084 + 0.008 * v) - 0.008)
    });
    arms(&mut s, jacket, jacket, 0.066, 0.050, 1.05);
    for i in 0..2 {
        if armed {
            hand(&mut s, i, gear, 1.05, Grip::Fist);
        } else {
            people::mitt(&mut s, i, gear, 1.05);
        }
    }

    // Padded vest: square plates front and back, soft sides, pale strips all round.
    let shell = |a: f32, y: f32, out: f32| {
        let square = 1.0 / a.sin().abs().max(a.cos().abs()).powf(0.55);
        let top = ((y - 1.30) / 0.12).clamp(0.0, 1.0);
        v3(
            a.sin() * (0.196 - 0.018 * top + out) * square.min(1.10),
            y,
            a.cos() * (0.158 - 0.030 * top + out) * square.min(1.12) + 0.004,
        )
    };
    s.on(b::TORSO, vest).grid(22, 7, true, Side::Cloth(0.016), |u, v| {
        let a = u * TAU;
        // Cut away under the arms.
        let y = 1.02 + (0.385 - 0.150 * a.sin().abs().powi(3)) * v;
        let quilt = 0.010 * (v * PI * 5.0).sin().abs();
        shell(a, y, quilt)
    });
    for (_, sd) in SIDES {
        s.on(b::TORSO, vest).limb(7, 5, &[
            [sd * 0.105, 1.375, -0.128, 0.036, 0.013],
            [sd * 0.108, 1.440, -0.060, 0.036, 0.014],
            [sd * 0.110, 1.440, 0.045, 0.036, 0.014],
            [sd * 0.106, 1.370, 0.136, 0.036, 0.013],
        ]);
    }
    s.on(b::TORSO, strip);
    for y in [1.075_f32, 1.205] {
        s.grid(22, 1, true, Side::Out, |u, v| shell(u * TAU, y + (v - 0.5) * 0.036, 0.019));
    }
    for (i, sd) in SIDES {
        for z in [-1.0_f32, 1.0] {
            s.on(b::TORSO, strip).grid(1, 3, false, Side::Cloth(0.004), |u, v| {
                shell(if z > 0.0 { sd * (0.62 + 0.13 * u) } else { PI - sd * (0.62 + 0.13 * u) }, 1.225 + 0.140 * v, 0.018)
            });
        }
        let (sh, el) = (p[b::UPPER_ARM[i]], p[b::FOREARM[i]]);
        let (a, c) = (sh.lerp(el, 0.52), sh.lerp(el, 0.64));
        s.on(b::UPPER_ARM[i], strip).limb(8, 1, &[
            [a.x, a.y, a.z - 0.006, 0.0675, 0.073],
            [c.x, c.y, c.z - 0.005, 0.0660, 0.071],
        ]);
    }
    // Belt, magazine pouches, holster, and a radio clipped to the left shoulder.
    s.on(b::TORSO, gear).band(16, 0.050, |a| v3(a.sin() * 0.196, 0.990, a.cos() * 0.152));
    for x in [-0.090_f32, 0.0, 0.090] {
        s.cuboid(v3(x, 1.045, 0.186 - x.abs() * 0.12), v3(0.036, 0.052, 0.022), Quat::from_rotation_y(x * 1.6));
    }
    s.cuboid(v3(-0.205, 0.925, 0.02), v3(0.022, 0.085, 0.040), Quat::from_rotation_z(-0.06));
    s.cuboid(v3(0.200, 0.940, -0.03), v3(0.026, 0.055, 0.050), Quat::from_rotation_z(0.06));
    let r = v3(0.120, 1.395, 0.146);
    let tilt = Quat::from_rotation_x(-0.35);
    s.cuboid(r, v3(0.027, 0.046, 0.019), tilt);
    s.rod(r + tilt * v3(0.016, 0.04, 0.0), r + tilt * v3(0.016, 0.155, 0.0), 0.006, 0.004);
    s.limb(5, 6, &[
        [0.128, 1.350, 0.156, 0.005, 0.005],
        [0.170, 1.250, 0.176, 0.005, 0.005],
        [0.190, 1.120, 0.150, 0.005, 0.005],
        [0.200, 0.980, 0.020, 0.005, 0.005],
    ]);

    head(&mut s, Face { skin, dark: shade, shade: [0.021, 0.010], gaunt: 0.3, width: 1.0 }, 0.985);
    // Ballistic helmet: level brow, dropped over the ears and neck; goggles pushed up on it.
    let c = v3(0.0, 1.645 * 0.985, 0.014);
    s.on(b::HEAD, helmet).grid(20, 7, true, Side::Cloth(0.012), |u, v| {
        let a = u * TAU;
        let (f, side) = (a.cos(), a.sin().abs());
        // Rim height by direction: brow, ear cut, nape.
        let rim = if f > 0.0 { 0.048 - 0.055 * side.powi(3) } else { -0.045 - 0.012 * side - 0.010 * f.abs() };
        let e = v * PI * 0.5;
        let y = rim + (0.140 - rim) * e.sin();
        let round = (1.0 - (y.max(0.0) / 0.142).powi(2)).max(0.0).sqrt();
        let lip = 1.0 + 0.045 * (1.0 - (v * 7.0).min(1.0));
        c + v3(a.sin() * 0.112 * round * lip, y, a.cos() * 0.130 * round * lip)
    });
    s.on(b::HEAD, gear);
    for e in [-1.0_f32, 1.0] {
        s.ball(8, 4, c + v3(0.040 * e, 0.084, 0.112), v3(0.036, 0.024, 0.016), Quat::from_rotation_y(0.30 * e) * Quat::from_rotation_x(-0.55));
        // Chin strap.
        s.limb(5, 4, &[
            [0.092 * e, c.y - 0.015, 0.030, 0.004, 0.008],
            [0.074 * e, c.y - 0.080, 0.045, 0.004, 0.008],
            [0.018 * e, c.y - 0.124, 0.066, 0.004, 0.008],
        ]);
    }
    s.band(18, 0.020, |a| c + v3(a.sin() * 0.106, 0.070, a.cos() * 0.122));

    people::cup(&mut s);
    people::phone(&mut s);
    people::broom(&mut s);
    // The same rifle again, brought up to the shoulder in a fight.
    let g = p[b::HELD[1]];
    let held = mat("held_gun", 0.13, 60);
    carbine(&mut s, b::HELD[1], held, held, g + v3(0.0, 0.055, -0.225), g + v3(0.0, 0.055, 0.520));

    if !armed {
        // Baton in a ring on the belt.
        s.on(b::TORSO, gear).rod(v3(0.232, 1.045, -0.060), v3(0.262, 0.560, -0.105), 0.017, 0.015);
        s.rod(v3(0.236, 0.975, -0.066), v3(0.262, 0.968, 0.010), 0.013, 0.012);
        return s.finish(true);
    }

    // Patched-up carbine on a sling, muzzle low to the left.
    let butt = v3(-0.170, 1.315, 0.190);
    let muzzle = v3(0.345, 0.835, 0.262);
    carbine(&mut s, b::PROP[1], steel, gear, butt, muzzle);
    s.on(b::PROP[1], gear).grid(18, 1, false, Side::Cloth(0.005), |u, v| {
        // Sling from the fore-end over the left shoulder, down the back, to the stock.
        let a = 0.75 + (TAU - 1.50) * u;
        shell(a, 1.265 + 0.165 * (a - 0.35).sin() * (1.0 - 0.15 * u), 0.026) + Vec3::Y * ((v - 0.5) * 0.030)
    });
    s.finish(true)
}

/// Flat lamp-oil can with a spout ahead, and a burning match for it.
fn oil_can(s: &mut Sculptor) {
    let g = s.p[b::HELD[1]];
    let tin = mat("held_oil_can", 0.40, 62);
    s.on(b::HELD[1], tin).cuboid(g + v3(0.0, -0.170, 0.0), v3(0.058, 0.115, 0.092), Quat::IDENTITY);
    s.rod(g + v3(0.0, -0.060, 0.070), g + v3(0.0, 0.060, 0.170), 0.018, 0.011);
    s.limb(5, 5, &[
        [g.x, g.y - 0.055, g.z - 0.075, 0.009, 0.009],
        [g.x, g.y - 0.006, g.z - 0.055, 0.010, 0.010],
        [g.x, g.y, g.z, 0.010, 0.010],
        [g.x, g.y - 0.006, g.z + 0.035, 0.010, 0.010],
        [g.x, g.y - 0.055, g.z + 0.045, 0.009, 0.009],
    ]);
    s.on(b::HELD[1], mat("held_oil_label", 0.80, 63)).cuboid(g + v3(0.0, -0.180, 0.0), v3(0.0595, 0.045, 0.060), Quat::IDENTITY);
    // In the other hand: a porcelain fuse with brass caps, and a door key.
    let l = s.p[b::HELD[0]];
    s.on(b::HELD[0], mat("held_fuse", 0.86, 66)).rod(l + v3(-0.055, 0.0, 0.0), l + v3(0.055, 0.0, 0.0), 0.021, 0.021);
    for e in [-1.0_f32, 1.0] {
        s.on(b::HELD[0], mat("held_fuse_caps", 0.34, 67)).rod(l + v3(0.050 * e, 0.0, 0.0), l + v3(0.076 * e, 0.0, 0.0), 0.024, 0.024);
        s.rod(l + v3(0.076 * e, 0.0, 0.0), l + v3(0.096 * e, 0.0, 0.0), 0.008, 0.008);
    }
    s.on(b::HELD[0], mat("held_key", 0.60, 68)).rod(l, l + v3(0.0, 0.0, 0.085), 0.0045, 0.0045);
    s.cuboid(l + v3(0.0, -0.011, 0.074), v3(0.0025, 0.010, 0.009), Quat::IDENTITY);
    s.ball(8, 4, l + v3(0.0, 0.0, -0.010), v3(0.004, 0.018, 0.016), Quat::IDENTITY);
    let o = g + v3(0.0, 0.020, 0.030);
    s.on(b::HELD[1], mat("held_match", 0.70, 64)).rod(o, o + v3(0.0, 0.035, 0.045), 0.0025, 0.0025);
    let fire = Mat { ember: 1.0, ..mat("held_match_fire", 0.90, 65) };
    s.on(b::HELD[1], fire).ball(7, 5, o + v3(0.0, 0.055, 0.047), v3(0.010, 0.026, 0.010), Quat::IDENTITY);
}

/// Patched-up carbine between two points.
fn carbine(s: &mut Sculptor, bone: usize, steel: Mat, gear: Mat, butt: Vec3, muzzle: Vec3) {
    let dir = (muzzle - butt).normalize();
    let at = |t: f32| butt.lerp(muzzle, t);
    // Magazine and grip hang down whichever way it points.
    let side = dir.cross(Vec3::Y).normalize();
    let up = side.cross(dir);
    let rot = Quat::from_mat4(&uc_core::Mat4::from_cols(dir.extend(0.0), up.extend(0.0), dir.cross(up).extend(0.0), uc_core::Vec4::W));
    let down = -up;
    s.on(bone, steel);
    s.cuboid(at(0.40), v3(0.105, 0.027, 0.018), rot);
    s.rod(at(0.55), at(1.0), 0.0095, 0.0085);
    s.rod(at(0.965), at(1.03), 0.0135, 0.0135);
    s.cuboid(at(0.38) - down * 0.040, v3(0.045, 0.013, 0.012), rot);
    s.cuboid(at(0.93) - down * 0.018, v3(0.005, 0.014, 0.004), rot);
    s.cuboid(at(0.47) + down * 0.072, v3(0.020, 0.052, 0.011), rot * Quat::from_rotation_z(0.16));
    s.on(bone, gear);
    s.cuboid(at(0.115), v3(0.078, 0.034, 0.015), rot);
    s.cuboid(at(0.66), v3(0.088, 0.022, 0.020), rot);
    s.cuboid(at(0.29) + down * 0.052, v3(0.014, 0.036, 0.013), rot * Quat::from_rotation_z(-0.30));
}

fn tailor_captain() -> (MeshAsset, CharacterRig) {
    let coat = mat("coat", 0.23, 1);
    let plate = mat("plate", 0.46, 2);
    let leather = mat("leather", 0.13, 3);
    let boot = mat("boots", 0.17, 4);
    let skin = mat("skin", 0.52, 5);
    let shade = mat("shade", 0.05, 6);
    let hair_mat = mat("silver_hair", 0.80, 7);
    let steel = mat("needle", 0.66, 8);
    let stitch = ember("stitches", 1.65, 9);

    let mut p = human_pivots(0.985, 0.172, 0.088);
    p[b::PROP[1]] = v3(-0.36, 0.0, 0.22);
    let mut s = Sculptor::new("tailor_captain", p);
    legs(&mut s, 0.985, leather, boot, 0.080, 0.053);
    s.on(b::PELVIS, leather).limb(9, 2, &[
        [0.0, 0.85, 0.0, 0.125, 0.10],
        [0.0, 0.94, 0.0, 0.152, 0.112],
        [0.0, 1.03, 0.0, 0.138, 0.104],
    ]);
    s.on(b::TORSO, coat).limb(14, 7, &[
        [0.0, 0.97, 0.0, 0.158, 0.120],
        [0.0, 1.05, 0.0, 0.142, 0.110],
        [0.0, 1.20, 0.010, 0.166, 0.132],
        [0.0, 1.33, 0.0, 0.180, 0.126],
        [0.0, 1.41, -0.01, 0.130, 0.092],
        [0.0, 1.46, -0.01, 0.076, 0.072],
    ]);
    // Salvaged armour plates riveted to the coat, and a stiff collar closed to the neck.
    for (y0, y1, wide) in [(1.385_f32, 1.225_f32, 1.45_f32), (1.215, 1.150, 1.75), (1.140, 1.080, 1.65)] {
        s.on(b::TORSO, plate).grid(8, 3, false, Side::Cloth(0.014), |u, v| {
            let a = (u - 0.5) * wide * (0.86 + 0.14 * v);
            let y = y0 + (y1 - y0) * v;
            let slim = ((1.20 - y) / 0.15).clamp(0.0, 1.0);
            let top = ((y - 1.30) / 0.10).clamp(0.0, 1.0);
            v3(a.sin() * (0.190 - 0.022 * slim - 0.012 * top), y, a.cos() * (0.150 - 0.018 * slim - 0.016 * top) + 0.006)
        });
    }
    s.on(b::NECK, coat).grid(14, 3, true, Side::Cloth(0.012), |u, v| {
        let a = u * TAU;
        let r = 0.083 + 0.012 * v;
        v3(a.sin() * r, 1.415 + 0.105 * v - 0.018 * a.cos() * v, a.cos() * r - 0.006)
    });
    arms(&mut s, coat, coat, 0.056, 0.043, 1.15);
    // One layered steel pauldron on the left shoulder and a vambrace.
    for k in 0..3 {
        let kf = k as f32;
        s.on(b::UPPER_ARM[0], plate).grid(10, 3, false, Side::Cloth(0.010), |u, v| {
            let a = (u - 0.5) * 3.3;
            let r = 0.088 - 0.004 * kf;
            let c = p[b::UPPER_ARM[0]];
            let e = 0.25 + v * 1.0;
            c + v3(
                -0.028 + e.sin() * r * a.cos().max(-0.1) + 0.012 * kf,
                0.012 + e.cos() * r - 0.052 * kf,
                a.sin() * r * (0.55 + 0.45 * e.sin()) * 1.12,
            )
        });
    }
    for (i, _) in SIDES {
        let (e, w) = (p[b::FOREARM[i]], p[b::HAND[i]]);
        let (a, c) = (e.lerp(w, 0.30), e.lerp(w, 0.88));
        s.on(b::FOREARM[i], plate).limb(8, 1, &[
            [a.x, a.y, a.z, 0.053, 0.056],
            [c.x, c.y, c.z, 0.043, 0.046],
        ]);
        hand(&mut s, i, leather, 0.94, if i == 1 { Grip::Fist } else { Grip::Open });
    }
    let skirt = Skirt {
        top: 1.0,
        hem: 0.30,
        waist: [0.160, 0.122],
        flare: [0.262, 0.225],
        tatter: 0.05,
        folds: 5.0,
        seed: 21,
    };
    skirt.panels(&mut s, coat, 0.14);
    s.on(b::TORSO, leather).band(16, 0.050, |a| v3(a.sin() * 0.167, 1.0, a.cos() * 0.130));
    s.cuboid(v3(0.150, 0.955, 0.060), v3(0.030, 0.045, 0.040), Quat::from_rotation_y(0.9));
    s.cuboid(v3(-0.155, 0.955, 0.050), v3(0.026, 0.040, 0.036), Quat::from_rotation_y(-0.9));
    s.cuboid(v3(0.110, 0.955, -0.115), v3(0.040, 0.048, 0.026), Quat::from_rotation_y(-0.6));
    s.cuboid(v3(0.0, 1.0, 0.133), v3(0.026, 0.030, 0.007), Quat::IDENTITY);

    // Glowing seams: across the chest, down the back, round the hem and cuffs.
    let half = v3(0.017, 0.0055, 0.0055);
    s.on(b::TORSO, stitch);
    stitches(&mut s, &seam(8, |t| {
        let a = 0.75 - 1.5 * t;
        v3(a.sin() * 0.205, 1.345 - 0.19 * t, a.cos() * 0.160 + 0.012)
    }), half);
    stitches(&mut s, &seam(9, |t| {
        let a = PI - 0.75 + 1.5 * t;
        v3(a.sin() * 0.180, 1.35 - 0.26 * t, a.cos() * 0.128)
    }), half);
    for (i, sd) in SIDES {
        let ring = |a: f32| skirt.point(sd * a, 0.80, 0.0) * v3(1.045, 1.0, 1.045);
        s.on(b::PANEL_FRONT[i], stitch);
        stitches(&mut s, &seam(6, |t| ring(0.25 + 1.3 * t) + Vec3::Y * 0.10 * t), half);
        s.on(b::PANEL_BACK[i], stitch);
        stitches(&mut s, &seam(7, |t| ring(1.65 + 1.45 * t) + Vec3::Y * 0.10 * (1.0 - t)), half);
    }
    head(&mut s, Face { skin, dark: shade, shade: [0.022, 0.010], gaunt: 1.0, width: 0.93 }, 0.985);
    // Cropped silver hair.
    hair(&mut s, b::HEAD, hair_mat, v3(0.0, 1.645 * 0.985 + 0.004, 0.014), v3(0.090, 0.127, 0.114), 66, 0.046, v3(0.15, -0.10, -0.8));

    // Two-metre sewing needle: eye at the top, point in the ground.
    let g = p[b::PROP[1]];
    s.on(b::PROP[1], steel);
    s.limb(7, 3, &[
        [g.x, 0.012, g.z, 0.004, 0.004],
        [g.x, 0.30, g.z, 0.014, 0.014],
        [g.x, 1.20, g.z, 0.017, 0.017],
        [g.x, 1.68, g.z, 0.020, 0.018],
    ]);
    s.grid(14, 6, true, Side::Out, |u, v| {
        let (a, c) = (u * TAU, v * TAU);
        let r = 0.011 * (1.0 + 0.25 * a.cos());
        g + v3(
            a.sin() * (0.026 + r * c.cos()),
            1.80 + a.cos() * (0.125 + r * c.cos()),
            r * c.sin(),
        )
    });
    s.finish(true)
}

fn tailor_heavy() -> (MeshAsset, CharacterRig) {
    let quilt = mat("quilt", 0.50, 1);
    let patch = mat("patch", 0.34, 2);
    let leather = mat("leather", 0.15, 3);
    let trouser = mat("trousers", 0.20, 4);
    let boot = mat("boots", 0.13, 5);
    let skin = mat("skin", 0.62, 6);
    let shade = mat("shade", 0.05, 7);
    let beard = mat("beard", 0.27, 8);
    let steel = mat("steel", 0.55, 9);
    let stitch = ember("stitches", 1.5, 10);

    let mut p = human_pivots(1.06, 0.30, 0.145);
    p[b::NECK] = v3(0.0, 1.56, 0.03);
    p[b::HEAD] = v3(0.0, 1.62, 0.05);
    for (i, sd) in SIDES {
        p[b::FOREARM[i]] = v3(sd * 0.41, 1.18, -0.03);
        p[b::HAND[i]] = v3(sd * 0.45, 0.915, 0.05);
        p[b::PANEL_FRONT[i]] = v3(sd * 0.16, 1.02, 0.16);
        p[b::PANEL_BACK[i]] = v3(sd * 0.16, 1.02, -0.16);
    }
    p[b::PROP[1]] = v3(-0.52, 0.0, 0.26);
    let mut s = Sculptor::new("tailor_heavy", p);
    legs(&mut s, 1.06, trouser, boot, 0.130, 0.082);
    s.on(b::PELVIS, trouser).limb(10, 2, &[
        [0.0, 0.90, 0.0, 0.21, 0.17],
        [0.0, 1.00, 0.0, 0.27, 0.21],
        [0.0, 1.12, 0.0, 0.28, 0.22],
    ]);
    // Mattress armour: quilted squares swell between the seams.
    let body = |a: f32, v: f32| {
        let st = [
            [0.99_f32, 0.290, 0.235, 0.015],
            [1.12, 0.330, 0.285, 0.045],
            [1.28, 0.330, 0.270, 0.040],
            [1.42, 0.310, 0.215, 0.010],
            [1.53, 0.225, 0.155, 0.000],
            [1.59, 0.110, 0.100, 0.010],
        ];
        let f = v * 5.0;
        let i = (f as usize).min(4);
        let t = f - i as f32;
        let t = t * t * (3.0 - 2.0 * t) * 0.35 + t * 0.65;
        let l = |k: usize| st[i][k] + (st[i + 1][k] - st[i][k]) * t;
        let puff = 1.0 + 0.070 * ((a * 7.0).sin().abs() * (v * PI * 6.0).sin().abs()).powf(0.5);
        v3(a.sin() * l(1) * puff, l(0), a.cos() * l(2) * puff + l(3))
    };
    s.on(b::TORSO, quilt).grid(28, 18, true, Side::Out, |u, v| body(u * TAU, v));
    s.on(b::TORSO, patch).grid(5, 4, false, Side::Cloth(0.012), |u, v| {
        let q = body(0.15 + 0.85 * u + 0.12 * v, 0.26 + 0.24 * v);
        q + v3(q.x, 0.0, q.z).normalize() * 0.016
    });
    s.on(b::TORSO, patch).grid(5, 4, false, Side::Cloth(0.012), |u, v| {
        let q = body(PI + 0.1 + 0.8 * u, 0.36 + 0.24 * v);
        q + v3(q.x, 0.0, q.z).normalize() * 0.016
    });
    arms(&mut s, quilt, leather, 0.108, 0.074, 1.05);
    for (i, sd) in SIDES {
        // Padded shoulder roll.
        let c = p[b::UPPER_ARM[i]];
        s.on(b::UPPER_ARM[i], quilt).ball(10, 6, c + v3(sd * 0.004, 0.0, 0.0), v3(0.128, 0.112, 0.146), Quat::from_rotation_z(-0.4 * sd));
        hand(&mut s, i, skin, 1.35, if i == 1 { Grip::Fist } else { Grip::Open });
    }
    let skirt = Skirt {
        top: 1.04,
        hem: 0.62,
        waist: [0.292, 0.240],
        flare: [0.355, 0.310],
        tatter: 0.06,
        folds: 9.0,
        seed: 31,
    };
    skirt.panels(&mut s, quilt, 0.12);
    s.on(b::TORSO, leather).band(18, 0.075, |a| {
        v3(a.sin() * 0.342, 1.045, a.cos() * 0.292 + 0.026)
    });
    // Load straps with buckles, and tool pouches on the belt.
    for (_, sd) in SIDES {
        s.grid(1, 10, false, Side::Cloth(0.010), |u, v| {
            let a = sd * (0.62 + 0.13 * u - 0.10 * v);
            let q = body(a, 0.96 - 0.90 * v);
            q + v3(q.x, 0.0, q.z).normalize_or(Vec3::Z) * 0.022
        });
        let q = body(sd * 0.62, 0.60);
        s.cuboid(q * v3(1.07, 1.0, 1.07), v3(0.036, 0.026, 0.008), Quat::from_rotation_y(sd * 0.62));
        s.cuboid(v3(sd * 0.265, 0.985, 0.200), v3(0.055, 0.062, 0.034), Quat::from_rotation_y(sd * 0.85));
    }
    // Bald head sunk between the shoulders, with a great beard.
    let y0 = 1.645 * 1.035;
    head(&mut s, Face { skin, dark: shade, shade: [0.022, 0.012], gaunt: 0.0, width: 1.20 }, 1.035);
    // One Tailor lets it grow to the belt, another keeps it square.
    for (name, long) in [("alt0_beard", 0.250), ("alt1_beard", 0.105)] {
        s.on(b::HEAD, mat(name, 0.27, 8)).blob(12, 9, |d| {
            let low = (-d.y).max(0.0);
            let strand = 1.0 + 0.08 * (d.x * 26.0).sin() * low;
            v3(
                d.x * (0.128 - 0.062 * low * low) * strand,
                y0 - 0.105 + d.y * if d.y > 0.0 { 0.060 } else { long },
                0.072 + d.z * 0.068 + 0.76 * long * low,
            )
        });
    }
    for e in [-1.0, 1.0] {
        s.on(b::HEAD, beard).ball(6, 4, v3(0.034 * e, y0 + 0.044, 0.112), v3(0.030, 0.009, 0.012), Quat::from_rotation_z(0.16 * e));
    }

    let half = v3(0.022, 0.0075, 0.0075);
    let on_body = |a: f32, v: f32| {
        let q = body(a, v);
        q + v3(q.x, 0.0, q.z).normalize() * 0.020
    };
    s.on(b::TORSO, stitch);
    stitches(&mut s, &seam(5, |t| on_body(0.12 + 0.12 * t, 0.25 + 0.26 * t)), half);
    stitches(&mut s, &seam(6, |t| on_body(-0.35 - 0.7 * t, 0.62 - 0.10 * t)), half);
    stitches(&mut s, &seam(6, |t| on_body(PI + 0.08 + 0.86 * t, 0.62)), half);

    // Giant shears planted point down.
    let g = p[b::PROP[1]];
    s.on(b::PROP[1], steel);
    for e in [-1.0_f32, 1.0] {
        s.grid(3, 5, false, Side::Cloth(0.030), |u, v| {
            let y = 0.02 + 0.68 * v;
            let w = 0.012 + 0.062 * v.powf(0.7);
            g + v3(e * (u * w - 0.004) , y, 0.008 * e)
        });
        s.limb(6, 4, &[
            [g.x + e * 0.030, 0.66, g.z, 0.026, 0.016],
            [g.x + e * 0.034, 0.80, g.z, 0.018, 0.015],
            [g.x + e * 0.062, 0.90, g.z, 0.017, 0.015],
        ]);
        s.grid(14, 6, true, Side::Out, |u, v| {
            let (a, c) = (u * TAU, v * TAU);
            let r = 0.017;
            g + v3(
                e * 0.085 + a.sin() * (0.062 + r * c.cos()),
                0.985 + a.cos() * (0.092 + r * c.cos()),
                r * c.sin(),
            )
        });
    }
    s.ball(8, 4, g + v3(0.0, 0.70, 0.0), v3(0.030, 0.030, 0.026), Quat::IDENTITY);
    s.finish(true)
}

fn quarantine_medic() -> (MeshAsset, CharacterRig) {
    let shirt = mat("shirt", 0.32, 1);
    let apron = mat("apron", 0.68, 2);
    let rubber = mat("rubber", 0.16, 3);
    let trouser = mat("trousers", 0.24, 4);
    let boot = mat("boots", 0.12, 5);
    let skin = mat("skin", 0.60, 6);
    let shade = mat("lens", 0.04, 7);
    let glass = mat("glass", 0.78, 8);
    let cloth = mat("cloth_mask", 0.55, 9);

    let mut p = human_pivots(0.99, 0.158, 0.080);
    p[b::HEAD] = v3(0.0, 1.515, 0.012);
    let mut s = Sculptor::new("quarantine_medic", p);
    street_legs(&mut s, 0.99, trouser, boot, 0.068, 0.050);
    s.on(b::PELVIS, trouser).limb(9, 2, &[
        [0.0, 0.86, 0.0, 0.110, 0.088],
        [0.0, 0.94, 0.0, 0.134, 0.096],
        [0.0, 1.04, 0.0, 0.118, 0.088],
    ]);
    s.rough = 0.03;
    s.on(b::TORSO, shirt).limb(12, 7, &[
        [0.0, 0.98, 0.0, 0.130, 0.095],
        [0.0, 1.08, 0.0, 0.118, 0.088],
        [0.0, 1.22, 0.0, 0.142, 0.100],
        [0.0, 1.34, -0.012, 0.158, 0.098],
        [0.0, 1.42, -0.016, 0.110, 0.078],
        [0.0, 1.47, -0.01, 0.060, 0.058],
    ]);
    s.rough = 0.0;
    arms(&mut s, shirt, rubber, 0.046, 0.041, 1.1);
    for (i, _) in SIDES {
        // Rolled rims of the elbow-long gloves.
        let (e, w) = (p[b::FOREARM[i]], p[b::HAND[i]]);
        let (a, c) = (e.lerp(w, 0.06), e.lerp(w, 0.16));
        s.on(b::FOREARM[i], rubber).limb(8, 1, &[
            [a.x, a.y, a.z, 0.052, 0.054],
            [c.x, c.y, c.z, 0.050, 0.052],
        ]);
        hand(&mut s, i, rubber, 1.02, Grip::Open);
    }
    // Waxed apron: bib on the chest, two long panels on the legs, ties behind.
    s.on(b::TORSO, apron).grid(10, 6, false, Side::Cloth(0.012), |u, v| {
        let a = (u - 0.5) * (1.5 + 1.2 * v);
        let y = 1.36 - 0.38 * v;
        let r = 0.150 + 0.004 * (v * 9.0).sin();
        v3(a.sin() * r, y, a.cos() * (0.113 + 0.006 * v))
    });
    let skirt = Skirt {
        top: 1.0,
        hem: 0.24,
        waist: [0.152, 0.120],
        flare: [0.215, 0.205],
        tatter: 0.05,
        folds: 5.0,
        seed: 44,
    };
    for (i, sd) in SIDES {
        s.on(b::PANEL_FRONT[i], apron);
        skirt.sheet(&mut s, -0.12 * sd, sd * 1.95, 12);
    }
    s.on(b::TORSO, rubber).band(14, 0.026, |a| v3(a.sin() * 0.158, 1.005, a.cos() * 0.126));
    // Bandolier with glass syringes.
    let sash = |a: f32| {
        let y = 1.215 - 0.175 * a.sin();
        let up = ((y - 1.31) / 0.12).max(0.0);
        v3(a.sin() * (0.168 - 0.050 * up), y, a.cos() * (0.128 - 0.020 * up))
    };
    s.on(b::TORSO, rubber).band(18, 0.045, sash);
    s.on(b::TORSO, glass);
    for k in 0..6 {
        let a = -0.85 + 0.34 * k as f32;
        let c = sash(a) + v3(a.sin(), 0.0, a.cos()) * 0.014;
        s.rod(c - v3(0.010, 0.040, 0.0), c + v3(0.010, 0.040, 0.0), 0.0095, 0.0095);
    }
    head(&mut s, Face { skin, dark: shade, shade: [0.022, 0.010], gaunt: 1.6, width: 0.90 }, 0.99);
    // Goggles: two round lenses in thick rims; 
    let c = 1.645 * 0.99;
    for e in [-1.0_f32, 1.0] {
        let o = v3(0.041 * e, c + 0.018, 0.106);
        s.on(b::HEAD, rubber).grid(12, 5, true, Side::Out, |u, v| {
            let (a, t) = (u * TAU, v * TAU);
            let r = 0.034 + 0.009 * t.cos();
            o + v3(a.sin() * r, a.cos() * r, 0.012 * t.sin() - 0.004)
        });
        s.on(b::HEAD, glass).ball(9, 4, o - v3(0.0, 0.0, 0.004), v3(0.030, 0.030, 0.011), Quat::IDENTITY);
    }
    s.on(b::HEAD, rubber).band(14, 0.020, |a| v3(a.sin() * 0.080, c + 0.022, a.cos() * 0.106 + 0.012));
    // Cloth mask pulled down around the neck.
    s.on(b::NECK, cloth).grid(12, 5, true, Side::Out, |u, v| {
        let (a, t) = (u * TAU, v * TAU);
        let r = 0.070 + 0.022 * t.cos();
        v3(a.sin() * r, 1.445 + 0.024 * t.sin(), a.cos() * r - 0.004)
    });
    s.finish(true)
}

fn drone() -> (MeshAsset, CharacterRig) {
    let hide = mat("hide", 0.30, 1);
    let ear = mat("ear", 0.40, 2);
    let pit = mat("ear_pit", 0.05, 3);
    let bone_mat = mat("teeth", 0.75, 4);
    let quill = mat("quills", 0.17, 5);
    let rag = mat("rags", 0.23, 6);

    let mut p = [v3(0.0, 0.36, -0.06); b::COUNT];
    p[b::TORSO] = v3(0.0, 0.38, -0.06);
    p[b::NECK] = v3(0.0, 0.58, 0.05);
    p[b::HEAD] = v3(0.0, 0.62, 0.10);
    p[b::JAW[0]] = v3(0.0, 0.585, 0.13);
    p[b::CORE] = v3(0.0, 0.475, 0.112);
    p[b::CAPE] = v3(0.0, 0.62, -0.10);
    for (i, sd) in SIDES {
        p[b::UPPER_ARM[i]] = v3(sd * 0.185, 0.585, 0.02);
        p[b::FOREARM[i]] = v3(sd * 0.285, 0.365, -0.04);
        p[b::HAND[i]] = v3(sd * 0.265, 0.135, 0.09);
        p[b::THIGH[i]] = v3(sd * 0.10, 0.345, -0.06);
        p[b::SHIN[i]] = v3(sd * 0.175, 0.210, 0.075);
        p[b::FOOT[i]] = v3(sd * 0.155, 0.055, -0.045);
    }
    let mut s = Sculptor::new("drone", p);
    s.rough = 0.07;
    s.on(b::PELVIS, hide).limb(10, 3, &[
        [0.0, 0.31, -0.06, 0.120, 0.110],
        [0.0, 0.38, -0.055, 0.150, 0.135],
        [0.0, 0.45, -0.04, 0.140, 0.130],
    ]);
    // Barrel body with a high hump.
    s.on(b::TORSO, hide).limb(12, 5, &[
        [0.0, 0.36, -0.05, 0.135, 0.125],
        [0.0, 0.46, -0.030, 0.165, 0.150],
        [0.0, 0.57, -0.020, 0.185, 0.140],
        [0.0, 0.64, 0.010, 0.120, 0.105],
    ]);
    s.on(b::NECK, hide).limb(8, 1, &[
        [0.0, 0.57, 0.02, 0.085, 0.080],
        [0.0, 0.63, 0.10, 0.070, 0.070],
    ]);
    // The head is one huge ear funnel, tilted up and forward.
    let tilt = Quat::from_rotation_x(-0.28);
    let c = p[b::HEAD];
    let funnel = |a: f32, v: f32, k: f32| {
        let r = 0.052 + 0.150 * v.powf(1.7) + 0.018 * (v * 20.0).sin() * 0.25;
        let lip = 1.0 + 0.10 * v * (a * 3.0 + 0.6).sin() + 0.05 * v * (a * 7.0).sin();
        c + tilt * v3(a.sin() * r * lip * k, 0.03 + a.cos() * r * lip * k * 1.02, 0.235 * v - 0.035)
    };
    s.rough = 0.0;
    s.on(b::HEAD, ear).grid(18, 7, true, Side::Cloth(0.022), |u, v| funnel(u * TAU, v, 1.0));
    s.on(b::HEAD, ear).ball(10, 6, c + v3(0.0, 0.015, -0.02), v3(0.085, 0.080, 0.085), Quat::IDENTITY);
    s.on(b::HEAD, pit).grid(14, 2, true, Side::Cloth(0.004), |u, v| {
        // Black throat of the ear with a ragged edge.
        let a = u * TAU;
        funnel(a, 0.56 + 0.05 * (a * 7.0).sin(), 0.93 * (1.0 - v))
    });
    // Small toothed mouth under the ear.
    s.on(b::HEAD, hide).ball(10, 5, c + v3(0.0, -0.040, 0.075), v3(0.074, 0.035, 0.070), Quat::IDENTITY);
    s.on(b::JAW[0], hide).ball(10, 5, c + v3(0.0, -0.082, 0.060), v3(0.066, 0.022, 0.068), Quat::IDENTITY);
    for k in 0..6 {
        let a = -0.95 + 0.38 * k as f32;
        let q = v3(a.sin() * 0.060, 0.0, 0.066 + a.cos() * 0.064);
        let len = 0.030 + 0.012 * hash(k, 3);
        let top = c + q + v3(0.0, -0.052, 0.004);
        s.on(b::HEAD, bone_mat).spike(top, top - Vec3::Y * len * 0.5, top + v3(0.0, -len, -0.004), 0.0075);
        let low = c + q * v3(0.92, 1.0, 0.96) + v3(0.006, -0.078, 0.0);
        s.on(b::JAW[0], bone_mat).spike(low, low + Vec3::Y * len * 0.4, low + v3(0.0, len * 0.8, 0.004), 0.0065);
    }
    for (i, sd) in SIDES {
        let (sh, el, wr) = (p[b::UPPER_ARM[i]], p[b::FOREARM[i]], p[b::HAND[i]]);
        let (hip, kn, an) = (p[b::THIGH[i]], p[b::SHIN[i]], p[b::FOOT[i]]);
        s.rough = 0.08;
        s.on(b::UPPER_ARM[i], hide).limb(8, 3, &[
            [sh.x, sh.y, sh.z, 0.064, 0.070],
            [(sh.x + el.x) * 0.5, (sh.y + el.y) * 0.5, sh.z - 0.02, 0.050, 0.054],
            [el.x, el.y, el.z, 0.042, 0.044],
        ]);
        s.on(b::FOREARM[i], hide).limb(8, 3, &[
            [el.x, el.y, el.z, 0.042, 0.044],
            [(el.x + wr.x) * 0.5, (el.y + wr.y) * 0.5, (el.z + wr.z) * 0.5 - 0.006, 0.048, 0.050],
            [wr.x, wr.y, wr.z, 0.030, 0.032],
        ]);
        s.on(b::THIGH[i], hide).limb(8, 3, &[
            [hip.x, hip.y, hip.z, 0.075, 0.082],
            [(hip.x + kn.x) * 0.5, (hip.y + kn.y) * 0.5 + 0.01, (hip.z + kn.z) * 0.5, 0.066, 0.070],
            [kn.x, kn.y, kn.z, 0.046, 0.048],
        ]);
        s.on(b::SHIN[i], hide).limb(8, 3, &[
            [kn.x, kn.y, kn.z, 0.046, 0.048],
            [(kn.x + an.x) * 0.5, (kn.y + an.y) * 0.5, (kn.z + an.z) * 0.5 - 0.012, 0.040, 0.046],
            [an.x, an.y, an.z, 0.030, 0.032],
        ]);
        s.rough = 0.0;
        // Splayed three-toed feet and hooked fingers.
        s.on(b::FOOT[i], hide).limb(7, 2, &[
            [an.x, 0.036, an.z - 0.028, 0.034, 0.034],
            [an.x, 0.036, an.z + 0.02, 0.042, 0.036],
            [an.x + sd * 0.008, 0.022, an.z + 0.090, 0.050, 0.021],
        ]);
        for k in -1..=1 {
            let o = v3(an.x + sd * 0.008 + 0.032 * k as f32, 0.018, an.z + 0.092);
            s.on(b::FOOT[i], quill).spike(o, o + v3(0.012 * k as f32, 0.006, 0.030), o + v3(0.020 * k as f32, -0.016, 0.062), 0.013);
        }
        s.on(b::HAND[i], hide).limb(7, 2, &[
            [wr.x, wr.y + 0.01, wr.z - 0.006, 0.028, 0.030],
            [wr.x, wr.y - 0.028, wr.z + 0.014, 0.024, 0.040],
            [wr.x, wr.y - 0.050, wr.z + 0.026, 0.020, 0.040],
        ]);
        for k in 0..4 {
            let kf = k as f32 - 1.5;
            let o = v3(wr.x, wr.y - 0.050, wr.z + 0.026 + 0.022 * kf);
            s.on(b::HAND[i], quill).spike(
                o,
                o + v3(sd * 0.022, -0.030, 0.018 + 0.010 * kf),
                o + v3(-sd * 0.012, -0.076, 0.034 + 0.018 * kf),
                0.0125,
            );
        }
    }
    // Quills down the spine and torn rags over the shoulders.
    s.on(b::CAPE, quill);
    for k in 0..16 {
        let (h1, h2, h3) = (hash(k, 71), hash(k, 72), hash(k, 73));
        let a = PI + (h1 - 0.5) * 2.2;
        let y = 0.40 + 0.23 * h2;
        let r = 0.150 - 0.10 * ((y - 0.56) / 0.09).max(0.0);
        let o = v3(a.sin() * r, y, a.cos() * r * 0.85 - 0.02);
        let out = v3(a.sin() * 0.7, 0.75, a.cos()).normalize();
        let len = 0.09 + 0.10 * h3;
        s.spike(o, o + out * len * 0.6, o + out * len + v3(0.0, -0.02, -0.03), 0.012);
    }
    s.on(b::CAPE, rag).grid(14, 4, false, Side::Cloth(0.012), |u, v| {
        let a = 1.15 + (TAU - 2.3) * u;
        let i = (u * 14.0).round() as i32;
        let cut = 0.55 * hash(i, 77) * if i % 2 == 0 { 0.4 } else { 1.0 };
        let e = (v * 1.7).min(1.0);
        v3(
            a.sin() * (0.115 + 0.095 * e),
            0.655 - 0.030 * v - 0.215 * v * v * (1.0 - cut),
            a.cos() * (0.100 + 0.075 * e) - 0.012,
        )
    });
    s.on(b::CORE, ember("core", 1.1, 7)).ball(6, 4, p[b::CORE], v3(0.026, 0.032, 0.018), Quat::from_rotation_z(0.5));
    s.finish(true)
}

fn stalker() -> (MeshAsset, CharacterRig) {
    let flesh = mat("sinew", 0.29, 1);
    let bone_mat = mat("bone", 0.56, 2);
    let void = mat("hollow", 0.045, 3);
    let skull = mat("skull", 0.62, 4);
    let claw = mat("claws", 0.13, 5);

    let mut p = [v3(0.0, 1.47, -0.12); b::COUNT];
    p[b::TORSO] = v3(0.0, 1.58, -0.15);
    p[b::NECK] = v3(0.0, 2.50, 0.10);
    p[b::HEAD] = v3(0.0, 2.68, 0.30);
    p[b::JAW[0]] = v3(0.03, 2.72, 0.24);
    p[b::JAW[1]] = v3(-0.03, 2.72, 0.24);
    p[b::CORE] = v3(0.0, 2.16, 0.055);
    p[b::CAPE] = v3(0.0, 2.35, -0.10);
    for (i, sd) in SIDES {
        p[b::UPPER_ARM[i]] = v3(sd * 0.36, 2.40, 0.04);
        p[b::FOREARM[i]] = v3(sd * 0.55, 1.62, -0.10);
        p[b::HAND[i]] = v3(sd * 0.52, 0.86, 0.14);
        p[b::THIGH[i]] = v3(sd * 0.15, 1.44, -0.12);
        p[b::SHIN[i]] = v3(sd * 0.22, 0.80, 0.17);
        p[b::FOOT[i]] = v3(sd * 0.22, 0.15, -0.14);
    }
    let mut s = Sculptor::new("stalker", p);
    s.rough = 0.10;
    // Hip bones and a waist you could close a hand around.
    s.on(b::PELVIS, flesh).limb(10, 3, &[
        [0.0, 1.36, -0.12, 0.110, 0.085],
        [0.0, 1.46, -0.12, 0.165, 0.110],
        [0.0, 1.56, -0.14, 0.105, 0.085],
    ]);
    for (_, sd) in SIDES {
        s.on(b::PELVIS, bone_mat).limb(6, 3, &[
            [sd * 0.055, 1.44, -0.215, 0.020, 0.018],
            [sd * 0.160, 1.535, -0.130, 0.024, 0.022],
            [sd * 0.120, 1.475, -0.015, 0.018, 0.018],
        ]);
    }
    let spine = |t: f32| {
        // Curves back at the ribs and forward to the neck.
        v3(0.0, 1.56 + 0.96 * t, -0.16 - 0.13 * (t * PI * 0.86).sin() + 0.21 * t * t)
    };
    s.on(b::TORSO, flesh).limb(9, 4, &[
        [0.0, 1.53, -0.14, 0.095, 0.080],
        [0.0, 1.68, -0.165, 0.070, 0.062],
        [0.0, 1.84, -0.175, 0.090, 0.075],
        [0.0, 1.98, -0.150, 0.130, 0.095],
    ]);
    // Dark chest cavity, then ribs around it.
    s.rough = 0.0;
    s.on(b::TORSO, void).ball(12, 7, v3(0.0, 2.17, -0.065), v3(0.170, 0.250, 0.115), Quat::IDENTITY);
    for k in 0..7 {
        let t = 0.36 + 0.088 * k as f32;
        let from = spine(t);
        let wide = [0.165, 0.200, 0.222, 0.232, 0.230, 0.212, 0.175][k];
        let deep = [0.215, 0.255, 0.275, 0.285, 0.275, 0.250, 0.210][k];
        for (_, sd) in SIDES {
            // Lower ribs stop short and leave the core exposed.
            let reach = [1.75_f32, 2.05, 2.30, 2.45, 2.70, 2.85, 2.95][k];
            s.on(b::TORSO, bone_mat).grid(5, 9, true, Side::Out, |u, v| {
                let a = v * reach;
                let q = from
                    + v3(
                        sd * a.sin() * wide,
                        -0.115 * v - 0.02 * (v * PI).sin(),
                        (1.0 - a.cos()) * 0.5 * deep,
                    );
                let c = u * TAU;
                let taper = 0.0165 * (1.0 - 0.55 * v * v) * if v > 0.99 { 0.2 } else { 1.0 };
                let out = v3(sd * a.sin(), 0.0, -a.cos()).normalize_or(Vec3::Z);
                q + out * (c.cos() * taper * 0.8) + Vec3::Y * (c.sin() * taper * 1.35)
            });
        }
    }
    // Broken sternum hanging above the gap.
    s.on(b::TORSO, bone_mat).limb(6, 2, &[
        [0.0, 2.44, 0.120, 0.030, 0.016],
        [0.0, 2.35, 0.142, 0.024, 0.014],
        [0.010, 2.27, 0.140, 0.010, 0.008],
    ]);
    // Shoulder girdle: collar bones, shoulder blades and the hump between them.
    s.rough = 0.06;
    s.on(b::TORSO, flesh).limb(10, 4, &[
        [-0.330, 2.405, 0.010, 0.062, 0.070],
        [-0.170, 2.475, -0.045, 0.085, 0.092],
        [0.0, 2.500, -0.050, 0.095, 0.110],
        [0.170, 2.475, -0.045, 0.085, 0.092],
        [0.330, 2.405, 0.010, 0.062, 0.070],
    ]);
    s.rough = 0.0;
    for (_, sd) in SIDES {
        s.on(b::TORSO, bone_mat).limb(5, 3, &[
            [sd * 0.030, 2.445, 0.115, 0.014, 0.014],
            [sd * 0.170, 2.485, 0.090, 0.015, 0.015],
            [sd * 0.330, 2.450, 0.035, 0.018, 0.018],
        ]);
        s.on(b::TORSO, bone_mat).grid(4, 5, false, Side::Cloth(0.022), |u, v| {
            let w = (v * PI * 0.9 + 0.3).sin();
            v3(sd * (0.080 + 0.05 * v + 0.130 * u * w), 2.44 - 0.27 * v - 0.05 * u, -0.165 - 0.045 * w * (1.0 - u) + 0.02 * v)
        });
    }
    // Vertebrae rise into spikes.
    for k in 0..12 {
        let t = 0.04 + 0.078 * k as f32;
        let o = spine(t) - v3(0.0, 0.0, 0.045);
        let len = 0.045 + 0.13 * (t * PI).sin().powi(2);
        s.on(b::TORSO, bone_mat).spike(o + v3(0.0, 0.0, 0.03), o - v3(0.0, -0.015, len * 0.6), o - v3(0.0, 0.035, len), 0.030);
    }
    // Neck thrust forward.
    s.rough = 0.10;
    s.on(b::NECK, flesh).limb(8, 4, &[
        [0.0, 2.46, -0.01, 0.085, 0.085],
        [0.0, 2.56, 0.10, 0.058, 0.064],
        [0.0, 2.63, 0.21, 0.050, 0.056],
        [0.0, 2.69, 0.30, 0.052, 0.054],
    ]);
    s.rough = 0.0;
    // Long smooth skull in two halves. The seam opens on black flesh and teeth.
    let c = v3(0.0, 2.715, 0.375);
    let nod = Quat::from_rotation_x(0.30);
    s.on(b::HEAD, void).blob(10, 8, |d| {
        c + nod * v3(d.x * 0.052, d.y * if d.y > 0.0 { 0.140 } else { 0.225 }, d.z * 0.140 - 0.020)
    });
    for (i, sd) in SIDES {
        s.on(b::JAW[i], skull).grid(9, 11, false, Side::Cloth(0.018), |u, v| {
            let a = u * PI;
            let f = v * PI;
            let d = v3(sd * a.sin() * f.sin(), f.cos(), a.cos() * f.sin());
            // Narrow muzzle below, swollen brow above.
            let low = (-d.y).max(0.0);
            let k = 1.0 - 0.52 * low.powf(1.4);
            c + nod
                * v3(
                    d.x * 0.100 * k + sd * 0.004,
                    d.y * if d.y > 0.0 { 0.168 } else { 0.285 },
                    d.z * (1.0 - 0.30 * low) * if d.z > 0.0 { 0.135 } else { 0.235 } + 0.045 * low,
                )
        });
        for k in 0..7 {
            let f = 0.75 + 0.27 * k as f32;
            let q = v3(sd * 0.012, f.cos() * if f.cos() > 0.0 { 0.150 } else { 0.250 }, 0.030 + f.sin() * 0.095);
            let len = 0.030 + 0.020 * hash(k, 9);
            s.on(b::JAW[i], bone_mat).spike(
                c + nod * q,
                c + nod * (q + v3(-sd * len * 0.3, 0.0, -0.004)),
                c + nod * (q + v3(-sd * len * 0.55, 0.006, -0.012)),
                0.0085,
            );
        }
    }
    for (i, sd) in SIDES {
        let (sh, el, wr) = (p[b::UPPER_ARM[i]], p[b::FOREARM[i]], p[b::HAND[i]]);
        let (hip, kn, an) = (p[b::THIGH[i]], p[b::SHIN[i]], p[b::FOOT[i]]);
        s.rough = 0.11;
        let m = sh.lerp(el, 0.35);
        s.on(b::UPPER_ARM[i], flesh).limb(8, 5, &[
            [sh.x, sh.y, sh.z, 0.064, 0.070],
            [m.x, m.y, m.z, 0.052, 0.060],
            [(sh.x + el.x) * 0.5 + sd * 0.012, sh.y - 0.52, -0.05, 0.036, 0.040],
            [el.x, el.y, el.z, 0.045, 0.048],
        ]);
        let m = el.lerp(wr, 0.28);
        s.on(b::FOREARM[i], flesh).limb(8, 5, &[
            [el.x, el.y, el.z, 0.045, 0.048],
            [m.x, m.y, m.z - 0.01, 0.046, 0.054],
            [el.x + (wr.x - el.x) * 0.7, el.y + (wr.y - el.y) * 0.7, el.z + (wr.z - el.z) * 0.7, 0.028, 0.032],
            [wr.x, wr.y, wr.z, 0.034, 0.036],
        ]);
        // Elbow spur.
        s.rough = 0.0;
        s.on(b::FOREARM[i], bone_mat).spike(el - v3(0.0, 0.02, 0.01), el + v3(sd * 0.01, 0.05, -0.08), el + v3(sd * 0.01, 0.15, -0.12), 0.030);
        // Palm and four fingers as long as a forearm.
        s.on(b::HAND[i], flesh).limb(7, 2, &[
            [wr.x, wr.y + 0.01, wr.z, 0.032, 0.034],
            [wr.x - sd * 0.004, wr.y - 0.075, wr.z + 0.020, 0.026, 0.056],
            [wr.x - sd * 0.008, wr.y - 0.140, wr.z + 0.036, 0.022, 0.055],
        ]);
        for k in 0..4 {
            let kf = k as f32 - 1.5;
            let o = v3(wr.x - sd * 0.008, wr.y - 0.135, wr.z + 0.036 + 0.031 * kf);
            let j = o + v3(sd * 0.050, -0.120, 0.012 + 0.040 * kf);
            let e = j + v3(-sd * 0.012, -0.125, 0.018 + 0.016 * kf);
            s.on(b::HAND[i], flesh).limb(5, 3, &[
                [o.x, o.y, o.z, 0.0155, 0.0155],
                [j.x, j.y, j.z, 0.0165, 0.0165],
                [e.x, e.y, e.z, 0.0110, 0.0110],
            ]);
            s.on(b::HAND[i], claw).spike(e + v3(0.0, 0.012, 0.0), e + v3(-sd * 0.010, -0.075, 0.018), e + v3(-sd * 0.075, -0.150, 0.010), 0.0140);
        }
        let o = wr + v3(-sd * 0.004, -0.050, 0.055);
        s.on(b::HAND[i], claw).spike(o, o + v3(-sd * 0.02, -0.06, 0.075), o + v3(-sd * 0.05, -0.17, 0.075), 0.0175);
        // Legs: long shanks, permanently bent.
        s.rough = 0.11;
        let m = hip.lerp(kn, 0.35);
        s.on(b::THIGH[i], flesh).limb(8, 5, &[
            [hip.x, hip.y, hip.z, 0.078, 0.088],
            [m.x, m.y, m.z, 0.068, 0.082],
            [hip.x + (kn.x - hip.x) * 0.75, hip.y + (kn.y - hip.y) * 0.75, hip.z + (kn.z - hip.z) * 0.75, 0.046, 0.052],
            [kn.x, kn.y, kn.z, 0.054, 0.056],
        ]);
        let m = kn.lerp(an, 0.28);
        s.on(b::SHIN[i], flesh).limb(8, 5, &[
            [kn.x, kn.y, kn.z, 0.054, 0.056],
            [m.x, m.y, m.z - 0.02, 0.046, 0.058],
            [kn.x + (an.x - kn.x) * 0.75, kn.y + (an.y - kn.y) * 0.75, kn.z + (an.z - kn.z) * 0.75, 0.028, 0.032],
            [an.x, an.y, an.z, 0.036, 0.038],
        ]);
        s.rough = 0.0;
        s.on(b::SHIN[i], bone_mat).ball(7, 4, kn + v3(0.0, 0.0, 0.040), v3(0.036, 0.050, 0.026), Quat::IDENTITY);
        s.on(b::FOOT[i], flesh).limb(7, 3, &[
            [an.x, 0.060, an.z - 0.060, 0.034, 0.050],
            [an.x, 0.095, an.z + 0.010, 0.040, 0.062],
            [an.x + sd * 0.006, 0.055, an.z + 0.150, 0.050, 0.034],
            [an.x + sd * 0.010, 0.026, an.z + 0.240, 0.056, 0.024],
        ]);
        for k in -1..=1 {
            let kf = k as f32;
            let o = v3(an.x + sd * 0.010 + 0.036 * kf, 0.026, an.z + 0.245);
            s.on(b::FOOT[i], claw).spike(o, o + v3(0.014 * kf, 0.022, 0.060), o + v3(0.026 * kf, -0.022, 0.125), 0.0165);
        }
    }
    // Hanging strips of dried sinew.
    s.on(b::CAPE, flesh);
    for k in 0..5 {
        let x = -0.20 + 0.10 * k as f32;
        let len = 0.26 + 0.30 * hash(k, 41);
        s.grid(1, 4, false, Side::Cloth(0.0), |u, v| {
            v3(
                x + (u - 0.5) * 0.045 * (1.0 - 0.8 * v) + 0.012 * wrinkle(v * 3.0, 0.0, k as f32),
                2.42 - len * v,
                -0.200 - 0.050 * (v * PI).sin(),
            )
        });
    }
    // Ember heart.
    s.on(b::CORE, ember("core", 1.75, 6)).blob(9, 7, |d| {
        let lump = 1.0 + 0.16 * wrinkle(d.x * 2.0 + d.z, d.y * 0.3, 2.0);
        p[b::CORE] + d * v3(0.056, 0.086, 0.050) * lump
    });
    s.finish(true)
}
