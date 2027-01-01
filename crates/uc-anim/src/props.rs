//! Built-in scenery with character: the Rift, a tarpaulin stall, the siren mast and the radio post.

use std::f32::consts::{PI, TAU};

use uc_core::{Quat, Vec3};

use crate::MeshAsset;
use crate::rig::bone;
use crate::sculpt::{Mat, Sculptor, Side, ember, hash, mat, v3};

pub(crate) fn build_all() -> Vec<MeshAsset> {
    vec![rift_wound(), market_stall(), siren_tower(), radio_post()]
}

fn sculptor(name: &'static str) -> Sculptor {
    Sculptor::new(name, [Vec3::ZERO; bone::COUNT])
}

/// Hard-edged beam between two points.
fn beam(s: &mut Sculptor, a: Vec3, z: Vec3, w: f32, d: f32) {
    let line = z - a;
    let rot = Quat::from_rotation_arc(Vec3::Y, line.normalize_or(Vec3::Y));
    s.cuboid((a + z) * 0.5, v3(w, line.length() * 0.5, d), rot);
}

/// Submesh order matters: the renderer's animator moves part 3 (loose shards) and part 4 (the
/// tear) of this mesh.
fn rift_wound() -> MeshAsset {
    let mut s = sculptor("rift_wound");
    let shard = |s: &mut Sculptor, m: Mat, base: Vec3, tip: Vec3, r: f32| {
        s.on(0, m);
        let mid = base.lerp(tip, 0.55) + v3((base.x - tip.x) * 0.35, 0.0, 0.0);
        s.spike(base, mid, tip, r);
    };
    // Heaved-up paving around the foot.
    let ground = mat("base_anchors", 0.17, 0);
    for k in 0..11 {
        let a = k as f32 / 11.0 * TAU + 0.3 * hash(k, 1);
        let r = 0.55 + 0.50 * hash(k, 2);
        let size = 0.12 + 0.14 * hash(k, 3);
        let c = v3(a.sin() * r, size * 0.45, a.cos() * r * 0.42);
        s.on(0, ground).cuboid(
            c,
            v3(size, size * 0.38, size * 0.7),
            Quat::from_rotation_y(a) * Quat::from_rotation_x(0.30 + 0.35 * hash(k, 4)),
        );
    }
    // Black glass teeth lean over the tear from both sides.
    let left = mat("obsidian_left", 0.12, 1);
    let right = mat("obsidian_right", 0.16, 2);
    for (k, (y, reach, r)) in [
        (0.0, 2.30, 0.27),
        (0.0, 1.35, 0.22),
        (0.0, 3.20, 0.20),
        (0.0, 0.80, 0.17),
    ]
    .into_iter()
    .enumerate()
    {
        let kf = k as f32;
        let z = [-0.10, 0.20, 0.02, -0.24][k];
        shard(&mut s, left, v3(-0.62 - 0.12 * kf, y, z), v3(-0.92 + 0.16 * kf, reach, z * 0.4), r);
        shard(&mut s, right, v3(0.60 + 0.13 * kf, y, -z), v3(0.98 - 0.20 * kf, reach * 0.93, -z * 0.5), r * 0.95);
    }
    shard(&mut s, left, v3(-0.66, 1.70, 0.02), v3(-0.10, 3.85, 0.02), 0.20);
    shard(&mut s, right, v3(0.70, 1.80, -0.02), v3(0.24, 3.55, -0.04), 0.17);
    // Splinters that no longer obey gravity.
    let loose = mat("obsidian_splinters", 0.22, 3);
    for k in 0..9 {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let c = v3(
            side * (0.62 + 0.45 * hash(k, 11)),
            1.5 + 1.75 * hash(k, 12),
            0.5 * (hash(k, 13) - 0.5),
        );
        let l = 0.10 + 0.15 * hash(k, 14);
        let tip = v3(-side * 0.35, 0.8, hash(k, 15) - 0.5).normalize() * l;
        s.on(0, loose).spike(c, c + tip * 0.5, c + tip, 0.045 + 0.02 * hash(k, 16));
        s.spike(c, c - tip * 0.3, c - tip * 0.6, 0.045 + 0.02 * hash(k, 16));
    }
    // The tear itself: a ragged lens with thin cracks running off it.
    let hot = ember("rift_core_ember", 2.35, 4);
    let spine = |v: f32| 0.10 * (v * 9.0).sin() + 0.05 * (v * 23.0 + 1.0).sin();
    s.on(0, hot).grid(8, 26, false, Side::Cloth(0.16), |u, v| {
        let row = (v * 26.0).round() as i32;
        let e = u * 2.0 - 1.0;
        let jag = 0.72 + 0.55 * hash(row, if e < 0.0 { 21 } else { 22 });
        let w = 0.21 * (v * PI).sin().max(0.0).powf(0.75) * jag;
        v3(spine(v) + e * w, 0.12 + 3.42 * v, 0.02 * (v * 7.0).sin())
    });
    for (v, dx, dy) in [(0.22, 0.48, 0.20), (0.35, -0.52, 0.32), (0.58, 0.44, 0.38), (0.72, -0.36, 0.30)] {
        let o = v3(spine(v), 0.12 + 3.42 * v, 0.0);
        s.spike(o, o + v3(dx * 0.6, dy * 0.3, 0.02), o + v3(dx, dy, 0.0), 0.035);
    }
    s.finish(false).0
}

/// Submesh order matters: the renderer treats parts 4 and up as cloth.
fn market_stall() -> MeshAsset {
    let mut s = sculptor("market_stall");
    let frame = mat("pipe_frame", 0.40, 0);
    let sheet_metal = mat("sheet_metal", 0.30, 1);
    let crate_m = mat("plastic_crates", 0.20, 2);
    let goods = mat("jerrycans_and_tins", 0.47, 3);
    let tarp = mat("tarpaulin", 0.36, 4);
    let patch = mat("tarpaulin_patches", 0.54, 5);
    let cord = mat("cords", 0.10, 6);

    // Bolted pipe frame; one leg is a replacement of another gauge.
    s.on(0, frame);
    let front = |sd: f32, y: f32| v3(sd * 1.30, y, 0.74);
    let back = |sd: f32, y: f32| v3(sd * 1.30, y, -0.74);
    for sd in [-1.0_f32, 1.0] {
        let r = if sd > 0.0 { 0.030 } else { 0.023 };
        s.rod(front(sd, 0.01), front(sd, 2.40), r, r);
        s.rod(back(sd, 0.01), back(sd, 2.05), 0.023, 0.023);
        s.rod(front(sd, 2.38), back(sd, 2.03), 0.020, 0.020);
        s.rod(front(sd, 0.16), back(sd, 1.55), 0.014, 0.014);
        s.rod(front(sd, 0.90), back(sd, 0.90), 0.018, 0.018);
        for p in [front(sd, 0.0), back(sd, 0.0)] {
            s.cuboid(p + Vec3::Y * 0.010, v3(0.070, 0.010, 0.070), Quat::IDENTITY);
        }
        for p in [front(sd, 2.38), back(sd, 2.03), front(sd, 0.90), back(sd, 0.90)] {
            s.ball(7, 4, p, v3(0.040, 0.044, 0.040), Quat::IDENTITY);
        }
    }
    s.rod(front(-1.0, 2.38), front(1.0, 2.38), 0.020, 0.020);
    s.rod(back(-1.0, 2.03), back(1.0, 2.03), 0.020, 0.020);
    s.rod(back(-1.0, 0.30), back(1.0, 0.30), 0.016, 0.016);

    // Counter top, and a front of corrugated roofing with one sheet put on crooked.
    s.on(0, sheet_metal).cuboid(v3(0.0, 0.928, 0.48), v3(1.36, 0.020, 0.30), Quat::IDENTITY);
    s.cuboid(v3(0.0, 0.895, 0.775), v3(1.36, 0.030, 0.008), Quat::IDENTITY);
    for (x, tilt, low) in [(-0.86_f32, 0.0_f32, 0.07_f32), (0.02, 0.025, 0.13), (0.88, -0.012, 0.05)] {
        let rot = Quat::from_rotation_z(tilt);
        s.grid(28, 1, false, Side::Cloth(0.0), |u, v| {
            let h = 0.86 - low;
            v3(x, low + h * 0.5, 0.735 + 0.004 * x) + rot * v3((u - 0.5) * 0.90, (0.5 - v) * h, 0.013 * (u * TAU * 7.0).cos())
        });
    }

    // Slatted plastic crates: two on the counter, a stack beside the back leg.
    let boxes = [
        (v3(-0.93, 0.948, 0.44), 0.06_f32),
        (v3(-0.42, 0.948, 0.46), -0.08),
        (v3(0.92, 0.0, -0.34), 0.10),
        (v3(0.90, 0.262, -0.36), -0.05),
    ];
    for (k, (o, turn)) in boxes.into_iter().enumerate() {
        let rot = Quat::from_rotation_y(turn);
        let put = |c: Vec3| o + rot * c;
        s.on(0, crate_m).cuboid(put(v3(0.0, 0.012, 0.0)), v3(0.215, 0.012, 0.155), rot);
        for y in [0.070, 0.150, 0.230] {
            for e in [-1.0_f32, 1.0] {
                s.cuboid(put(v3(0.0, y, 0.152 * e)), v3(0.215, 0.024, 0.008), rot);
                s.cuboid(put(v3(0.210 * e, y, 0.0)), v3(0.008, 0.024, 0.150), rot);
            }
        }
        for (x, z) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            s.cuboid(put(v3(0.207 * x, 0.128, 0.148 * z)), v3(0.014, 0.126, 0.014), rot);
        }
        if k != 2 {
            s.on(0, goods);
            for j in 0..5 {
                let c = v3((j % 3) as f32 * 0.128 - 0.128, 0.205, (j / 3) as f32 * 0.140 - 0.070);
                s.ball(7, 4, put(c), v3(0.066, 0.058, 0.066), Quat::from_rotation_y(j as f32));
            }
        }
    }

    // Jerrycans with pressed sides and a three-bar handle.
    s.on(0, goods);
    for (o, turn, k) in [
        (v3(0.62, 0.948, 0.50), 0.25_f32, 0.72_f32),
        (v3(0.95, 0.948, 0.44), -0.12, 0.72),
        (v3(-0.98, 0.0, -0.30), 0.35, 1.0),
        (v3(-0.62, 0.0, -0.42), -0.20, 1.0),
    ] {
        let rot = Quat::from_rotation_y(turn);
        let put = |c: Vec3| o + rot * (c * k);
        s.cuboid(put(v3(0.0, 0.205, 0.0)), v3(0.170, 0.190, 0.066) * k, rot);
        s.cuboid(put(v3(-0.030, 0.400, 0.0)), v3(0.120, 0.018, 0.050) * k, rot);
        for e in [-1.0_f32, 1.0] {
            for t in [0.80_f32, -0.80] {
                s.cuboid(put(v3(0.0, 0.205, 0.068 * e)), v3(0.165, 0.011, 0.006) * k, rot * Quat::from_rotation_z(t));
            }
        }
        for z in [-0.036, 0.0, 0.036] {
            s.rod(put(v3(-0.120, 0.452, z)), put(v3(0.050, 0.452, z)), 0.009 * k, 0.009 * k);
        }
        for x in [-0.120, 0.050] {
            s.cuboid(put(v3(x, 0.432, 0.0)), v3(0.010, 0.026, 0.044) * k, rot);
        }
        s.rod(put(v3(0.120, 0.390, 0.0)), put(v3(0.158, 0.442, 0.0)), 0.026 * k, 0.024 * k);
    }
    // Tins and bottles.
    for (x, z, r, h) in [
        (0.02_f32, 0.42_f32, 0.045_f32, 0.115_f32),
        (0.13, 0.50, 0.045, 0.115),
        (0.075, 0.46, 0.045, 0.230),
        (0.26, 0.40, 0.034, 0.235),
        (0.34, 0.50, 0.034, 0.215),
    ] {
        let y = 0.948;
        if r > 0.04 {
            let low = y + h - 0.115;
            s.limb(9, 3, &[
                [x, low + 0.002, z, r * 0.90, r * 0.90],
                [x, low + 0.006, z, r, r],
                [x, low + 0.108, z, r, r],
                [x, low + 0.112, z, 0.004, 0.004],
            ]);
        } else {
            s.limb(8, 5, &[
                [x, y + 0.02, z, r, r],
                [x, y + h * 0.55, z, r, r],
                [x, y + h * 0.78, z, r * 0.38, r * 0.38],
                [x, y + h, z, r * 0.40, r * 0.40],
            ]);
        }
    }

    // Tarpaulin pulled over the frame: it sags between the pipes and flaps at the front.
    let sheet = |u: f32, v: f32| {
        let x = -1.46 + 2.92 * u;
        let sag = 0.115 * (v * PI).sin() * (0.55 + 0.45 * (u * PI).sin());
        let crease = 0.012 * (u * 31.0 + v * 9.0).sin() * (v * PI).sin();
        v3(x, 2.430 - 0.375 * v - sag + crease, 0.88 - 1.74 * v)
    };
    s.on(0, tarp).grid(16, 9, false, Side::Cloth(0.014), sheet);
    s.grid(20, 3, false, Side::Cloth(0.012), |u, v| {
        let i = (u * 20.0).round() as i32;
        let torn = if (12..=13).contains(&i) { 0.45 } else { 1.0 - 0.10 * hash(i, 31) };
        sheet(u, 0.0) + v3(0.0, -0.215 * v * torn, 0.022 * v + 0.016 * v * (u * 26.0).sin())
    });
    // One side is let down against the wind.
    s.grid(8, 5, false, Side::Cloth(0.012), |u, v| {
        let top = sheet(0.045, 0.10 + 0.86 * u);
        let low = 1.02 + 0.10 * (u * 5.0).sin();
        v3(top.x - 0.03 - 0.025 * (v * PI).sin() * (u * 11.0).cos(), top.y + (low - top.y) * v, top.z)
    });
    for (u0, u1, v0, v1) in [(0.14, 0.33, 0.14, 0.44), (0.62, 0.86, 0.46, 0.80), (0.40, 0.50, 0.62, 0.78)] {
        s.on(0, patch).grid(4, 4, false, Side::Cloth(0.012), |u, v| {
            sheet(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v) + Vec3::Y * 0.014
        });
    }
    // Elastic cords through the eyelets.
    s.on(0, cord);
    for k in 0..7 {
        let u = 0.06 + 0.147 * k as f32;
        let p = sheet(u, 1.0);
        s.rod(p, v3(p.x * 0.985, 2.03, -0.74), 0.007, 0.007);
    }
    for sd in [-1.0_f32, 1.0] {
        let p = sheet(0.5 + 0.49 * sd, 0.0);
        s.rod(p - Vec3::Y * 0.19, front(sd, 1.62), 0.007, 0.007);
    }
    s.finish(false).0
}

fn siren_tower() -> MeshAsset {
    let mut s = sculptor("siren_tower");
    let concrete = mat("concrete_plinth", 0.35, 0);
    let legs = mat("truss_legs", 0.19, 1);
    let brace = mat("truss_bracing", 0.26, 2);
    let cap = mat("cap_and_mast", 0.13, 3);
    let horn = mat("siren_horns", 0.38, 4);
    let dark = cap;

    s.on(0, concrete);
    s.cuboid(v3(0.0, 0.16, 0.0), v3(0.78, 0.16, 0.78), Quat::IDENTITY);
    s.cuboid(v3(0.0, 0.39, 0.0), v3(0.60, 0.07, 0.60), Quat::IDENTITY);
    let corners = [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let leg = |t: f32, (sx, sz): (f32, f32)| {
        let half = 0.50 - 0.28 * t;
        v3(sx * half, 0.46 + 4.16 * t, sz * half)
    };
    for c in corners {
        s.on(0, legs);
        beam(&mut s, leg(0.0, c), leg(1.0, c), 0.040, 0.040);
        s.on(0, concrete).cuboid(leg(0.0, c), v3(0.09, 0.03, 0.09), Quat::IDENTITY);
    }
    s.on(0, brace);
    for k in 0..4 {
        let (t0, t1) = (k as f32 * 0.25, (k + 1) as f32 * 0.25);
        for i in 0..4 {
            let (a, c) = (corners[i], corners[(i + 1) % 4]);
            beam(&mut s, leg(t1, a), leg(t1, c), 0.022, 0.022);
            // One brace per bay, alternating, so the lattice stays readable from afar.
            if (i + k) % 2 == 0 {
                beam(&mut s, leg(t0, a), leg(t1, c), 0.018, 0.018);
            } else {
                beam(&mut s, leg(t0, c), leg(t1, a), 0.018, 0.018);
            }
        }
    }
    // Ladder up the front.
    for sd in [-1.0_f32, 1.0] {
        beam(&mut s, v3(sd * 0.14, 0.46, 0.56), v3(sd * 0.12, 4.60, 0.28), 0.014, 0.014);
    }
    for k in 0..13 {
        let t = (k as f32 + 0.5) / 13.0;
        let (y, z) = (0.46 + 4.14 * t, 0.56 - 0.28 * t);
        beam(&mut s, v3(-0.13, y, z), v3(0.13, y, z), 0.010, 0.010);
    }
    s.on(0, cap);
    s.cuboid(v3(0.0, 4.65, 0.0), v3(0.36, 0.04, 0.36), Quat::IDENTITY);
    s.limb(10, 1, &[[0.0, 4.72, 0.0, 0.13, 0.13], [0.0, 4.92, 0.0, 0.11, 0.11]]);
    // Beacon in a wire cage above the horns; it stays grey, orange belongs to real danger.
    s.limb(9, 1, &[[0.0, 4.94, 0.0, 0.085, 0.085], [0.0, 4.985, 0.0, 0.085, 0.085]]);
    for k in 0..4 {
        let a = PI * 0.25 + k as f32 * PI * 0.5;
        let o = v3(a.sin(), 0.0, a.cos()) * 0.080;
        s.rod(v3(0.0, 4.99, 0.0) + o, v3(0.0, 5.145, 0.0) + o * 0.75, 0.007, 0.007);
    }
    s.limb(9, 1, &[[0.0, 5.150, 0.0, 0.064, 0.064], [0.0, 5.170, 0.0, 0.040, 0.040]]);
    // Switch cabinet at eye height with a conduit running up one leg.
    s.cuboid(v3(-0.02, 1.52, -0.50), v3(0.19, 0.27, 0.10), Quat::IDENTITY);
    s.cuboid(v3(-0.02, 1.805, -0.51), v3(0.22, 0.014, 0.13), Quat::from_rotation_x(-0.10));
    s.rod(v3(0.10, 1.79, -0.44), v3(0.10, 4.62, -0.22), 0.018, 0.018);
    s.on(0, mat("beacon_glass", 0.80, 6)).ball(9, 6, v3(0.0, 5.055, 0.0), v3(0.050, 0.082, 0.050), Quat::IDENTITY);
    // Four flared horns at uneven angles, like drooping flowers.
    for (k, (a, tilt)) in [(PI * 0.5, 0.10), (-PI * 0.5, 0.02), (0.15, 0.22), (PI + 0.1, -0.04)].into_iter().enumerate() {
        let rot = Quat::from_rotation_y(a) * Quat::from_rotation_x(tilt);
        let o = v3(0.0, 4.86, 0.0);
        let long = [0.62, 0.62, 0.52, 0.46][k];
        s.on(0, horn).grid(12, 5, true, Side::Cloth(0.012), |u, v| {
            let r = 0.050 + 0.175 * v.powf(2.4);
            o + rot * v3((u * TAU).sin() * r, (u * TAU).cos() * r, 0.08 + long * v)
        });
        s.on(0, dark).ball(9, 3, o + rot * v3(0.0, 0.0, 0.08 + long * 0.62), v3(0.088, 0.088, 0.012), rot);
    }
    s.finish(false).0
}

fn radio_post() -> MeshAsset {
    let mut s = sculptor("radio_post");
    let concrete = mat("concrete_block", 0.38, 0);
    let pipe = mat("pipe_stand", 0.24, 1);
    let case = mat("radio_case", 0.33, 2);
    let grille = mat("speaker_grille", 0.08, 3);
    let chrome = mat("chrome_and_dial", 0.72, 4);
    let wire = mat("cable", 0.12, 5);

    // Kerb block with a chipped corner, a pipe set in it and a welded plate on top.
    s.on(0, concrete).cuboid(v3(0.0, 0.11, 0.0), v3(0.35, 0.11, 0.27), Quat::IDENTITY);
    s.cuboid(v3(0.02, 0.235, 0.0), v3(0.20, 0.035, 0.16), Quat::from_rotation_y(0.05));
    s.on(0, pipe).limb(9, 1, &[[0.0, 0.24, 0.0, 0.045, 0.045], [0.0, 0.70, 0.0, 0.045, 0.045]]);
    s.limb(9, 1, &[[0.0, 0.285, 0.0, 0.064, 0.064], [0.0, 0.305, 0.0, 0.064, 0.064]]);
    s.cuboid(v3(0.0, 0.715, 0.0), v3(0.27, 0.010, 0.13), Quat::IDENTITY);
    for e in [-1.0_f32, 1.0] {
        beam(&mut s, v3(0.045 * e, 0.55, 0.0), v3(0.215 * e, 0.705, 0.0), 0.012, 0.018);
        // Bent flat iron keeps the set from walking off.
        s.cuboid(v3(0.310 * e, 0.80, 0.0), v3(0.006, 0.090, 0.030), Quat::IDENTITY);
    }

    // Transistor radio: long plastic case, round speaker, tuning scale, knobs, carrying handle.
    s.on(0, case).cuboid(v3(0.0, 0.895, 0.0), v3(0.300, 0.165, 0.085), Quat::IDENTITY);
    s.cuboid(v3(0.0, 0.895, 0.0), v3(0.288, 0.177, 0.075), Quat::IDENTITY);
    for e in [-1.0_f32, 1.0] {
        s.cuboid(v3(0.235 * e, 1.100, 0.0), v3(0.012, 0.045, 0.016), Quat::IDENTITY);
    }
    s.limb(6, 4, &[
        [-0.245, 1.142, 0.0, 0.014, 0.018],
        [0.0, 1.152, 0.0, 0.014, 0.018],
        [0.245, 1.142, 0.0, 0.014, 0.018],
    ]);
    s.on(0, grille).ball(20, 6, v3(-0.135, 0.895, 0.085), v3(0.128, 0.128, 0.006), Quat::IDENTITY);
    s.cuboid(v3(0.140, 0.985, 0.087), v3(0.125, 0.036, 0.004), Quat::IDENTITY);
    for k in 0..6 {
        s.cuboid(v3(0.140, 0.885 - 0.020 * k as f32 * 0.6, 0.0865), v3(0.110, 0.0025, 0.003), Quat::IDENTITY);
    }
    s.on(0, chrome);
    for k in 0..7 {
        let y = 0.895 + 0.031 * (k as f32 - 3.0);
        let half = (0.0150 - (y - 0.895) * (y - 0.895)).max(0.0).sqrt();
        s.cuboid(v3(-0.135, y, 0.0960), v3(half, 0.0045, 0.004), Quat::IDENTITY);
    }
    s.cuboid(v3(0.140, 0.997, 0.092), v3(0.112, 0.009, 0.003), Quat::IDENTITY);
    s.cuboid(v3(0.185, 0.985, 0.094), v3(0.003, 0.030, 0.003), Quat::IDENTITY);
    for (x, r) in [(0.065, 0.020), (0.130, 0.020), (0.215, 0.032)] {
        s.limb(10, 1, &[[x, 0.785, 0.088, r, r], [x, 0.785, 0.108, r * 0.9, r * 0.9]]);
    }
    // Telescopic aerial, bent once and straightened badly.
    s.rod(v3(0.255, 1.07, -0.055), v3(0.300, 1.30, -0.070), 0.008, 0.007);
    s.rod(v3(0.300, 1.30, -0.070), v3(0.320, 1.53, -0.050), 0.005, 0.004);
    s.ball(6, 4, v3(0.320, 1.538, -0.050), v3(0.010, 0.012, 0.010), Quat::IDENTITY);
    s.on(0, wire).limb(5, 9, &[
        [-0.220, 0.80, -0.090, 0.009, 0.009],
        [-0.255, 0.66, -0.170, 0.009, 0.009],
        [-0.120, 0.50, -0.120, 0.009, 0.009],
        [-0.090, 0.32, -0.110, 0.009, 0.009],
        [-0.200, 0.235, -0.210, 0.009, 0.009],
        [-0.330, 0.012, -0.285, 0.009, 0.009],
    ]);
    // Insulating tape around the pipe.
    s.limb(9, 1, &[[0.0, 0.485, 0.0, 0.049, 0.049], [0.0, 0.520, 0.0, 0.049, 0.049]]);
    s.finish(false).0
}
