//! Ordinary people of the city and the villages. Built to stand around in crowds: no separate
//! fingers, few surfaces per limb, and no glowing parts.

use super::*;

pub(super) fn build() -> Vec<(MeshAsset, CharacterRig)> {
    vec![
        market_woman(),
        tram_driver(),
        teenager(),
        old_man(),
        village_trader(),
        barista(),
        waiter(),
        waitress(),
        cafe_friend(),
        office_worker(),
        student_girl(),
        builder(),
        mother(),
        child(),
        jogger_old(),
    ]
}

/// Hand with the fingers kept together, curled a little.
pub(super) fn mitt(s: &mut Sculptor, i: usize, m: Mat, k: f32) {
    let sd = SIDES[i].1;
    let (elbow, w) = (s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
    let d = (w - elbow).normalize();
    let inward = v3(-sd, 0.0, 0.0);
    let (a, c, e) = (w - d * 0.02, w + d * 0.05 * k, w + d * 0.092 * k);
    let t = e + d * 0.050 * k + inward * 0.030 * k;
    s.on(b::HAND[i], m).limb(7, 4, &[
        [a.x, a.y, a.z, 0.021 * k, 0.026 * k],
        [c.x, c.y, c.z, 0.019 * k, 0.041 * k],
        [e.x, e.y, e.z, 0.016 * k, 0.037 * k],
        [t.x, t.y, t.z, 0.012 * k, 0.030 * k],
    ]);
    let (r, q) = (w + d * 0.02 * k + v3(0.0, 0.0, 0.028 * k), w + d * 0.080 * k + v3(0.0, 0.0, 0.046 * k) + inward * 0.018 * k);
    s.limb(5, 1, &[
        [r.x, r.y, r.z, 0.014 * k, 0.014 * k],
        [q.x, q.y, q.z, 0.010 * k, 0.010 * k],
    ]);
}

/// Trunk in clothes: half widths at hem, waist, chest and shoulders.
fn trunk(s: &mut Sculptor, m: Mat, h: f32, w: [f32; 4], deep: f32) {
    s.rough = 0.03;
    s.on(b::TORSO, m).limb(12, 6, &[
        [0.0, 0.97 * h, 0.0, w[0], w[0] * deep],
        [0.0, 1.07 * h, 0.0, w[1], w[1] * deep],
        [0.0, 1.21 * h, 0.006, w[2], w[2] * deep],
        [0.0, 1.34 * h, -0.002, w[3], w[3] * deep * 0.92],
        [0.0, 1.425 * h, -0.010, w[3] * 0.72, w[3] * 0.52],
        [0.0, 1.475 * h, -0.010, 0.076, 0.070],
    ]);
    s.rough = 0.0;
}

fn hips(s: &mut Sculptor, m: Mat, h: f32, w: f32) {
    s.on(b::PELVIS, m).limb(9, 2, &[
        [0.0, 0.86 * h, 0.0, w * 0.84, w * 0.64],
        [0.0, 0.95 * h, 0.0, w, w * 0.74],
        [0.0, 1.04 * h, 0.0, w * 0.95, w * 0.71],
    ]);
}

/// Thick ring of cloth or fur around the neck.
fn ruff(s: &mut Sculptor, bone: usize, m: Mat, c: Vec3, r: [f32; 2], thick: f32, lumps: f32) {
    s.on(bone, m).grid(14, 5, true, Side::Out, |u, v| {
        let (a, t) = (u * TAU, v * TAU);
        let k = thick * (1.0 + lumps * (a * 5.0 + 3.0 * (a * 2.0).sin()).sin());
        c + v3(a.sin() * (r[0] + k * t.cos()), k * t.sin() - 0.018 * a.cos(), a.cos() * (r[1] + k * t.cos()))
    });
}

/// Strap over one shoulder; `side` is the shoulder it rests on.
fn strap(s: &mut Sculptor, m: Mat, side: f32, h: f32, r: [f32; 2], drop: f32) {
    s.on(b::TORSO, m).grid(18, 1, true, Side::Cloth(0.006), |u, v| {
        let a = u * TAU;
        let y = (1.215 + drop * a.sin() * side) * h;
        let k = ((y / h - 1.31) / 0.13).clamp(0.0, 1.0);
        v3(a.sin() * (r[0] - 0.060 * k), y + (v - 0.5) * 0.036, a.cos() * (r[1] - 0.030 * k))
    });
}

fn brows(s: &mut Sculptor, m: Mat, h: f32, thick: f32) {
    let c = v3(0.0, 1.645 * h, 0.022);
    s.on(b::BROWS, m);
    for e in [-1.0_f32, 1.0] {
        // Bent along the forehead, thickest near the nose.
        let at = |x: f32, lift: f32, k: f32| {
            let y = 0.034 + lift;
            [x * e, c.y + y, c.z + face_front(0.97, x, y) + 0.001, thick * k, 0.0045]
        };
        s.limb(5, 4, &[at(0.014, 0.000, 0.9), at(0.027, 0.004, 1.0), at(0.040, 0.005, 0.8), at(0.051, 0.000, 0.35)]);
    }
}

/// Beard from ear to ear along the jaw, below the mouth, with a ragged edge `len` under the chin.
fn beard(s: &mut Sculptor, m: Mat, h: f32, len: f32) {
    let c = v3(0.0, 1.645 * h, 0.022);
    s.on(b::HEAD, m).grid(16, 4, false, Side::Cloth(0.010), |u, v| {
        let a = (u - 0.5) * 3.0;
        let mid = (a * 0.60).cos().powi(2);
        let i = (u * 16.0).round() as i32;
        let top = -0.004 - 0.074 * mid;
        let end = -0.066 - (0.062 + len) * mid - if i % 2 == 0 { 0.004 } else { 0.022 };
        let y = top + (end - top) * v;
        // Follows the narrowing jaw, then hangs free.
        let jaw = 1.0 - 0.34 * (-y / 0.12).clamp(0.0, 1.0).powi(2);
        let puff = 0.010 * (v * PI).sin() + 0.004 * (a * 11.0).sin() * v;
        // Lies close to the cheek at the ears and stands off at the chin.
        let puff = puff * (0.25 + 0.75 * mid);
        c + v3(a.sin() * ((0.079 + 0.007 * mid) * jaw + puff), y, a.cos() * (0.090 * jaw + 0.006 + puff) + 0.026 * mid)
    });
    for e in [-1.0_f32, 1.0] {
        s.ball(6, 3, c + v3(0.020 * e, -0.047, 0.104), v3(0.026, 0.009, 0.011), Quat::from_rotation_z(-0.30 * e));
    }
}

fn market_woman() -> (MeshAsset, CharacterRig) {
    let coat = mat("cardigan", 0.36, 1);
    let skirt_m = mat("skirt", 0.22, 2);
    let apron = mat("apron", 0.62, 3);
    let scarf = mat("headscarf", 0.50, 4);
    let boot = mat("boots", 0.12, 5);
    let skin = mat("skin", 0.62, 6);
    let shade = mat("shade", 0.05, 7);
    const H: f32 = 0.945;

    let mut s = Sculptor::new("market_woman", human_pivots(H, 0.178, 0.092));
    street_legs(&mut s, H, skirt_m, boot, 0.076, 0.052);
    hips(&mut s, skirt_m, H, 0.172);
    trunk(&mut s, coat, H, [0.176, 0.160, 0.178, 0.178], 0.80);
    arms(&mut s, coat, coat, 0.060, 0.046, 1.10);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.92);
    }
    let skirt = Skirt {
        top: 1.0 * H,
        hem: 0.27,
        waist: [0.172, 0.138],
        flare: [0.265, 0.245],
        tatter: 0.02,
        folds: 9.0,
        seed: 5,
    };
    skirt.panels(&mut s, skirt_m, -0.10);
    // Apron with a bib; the lower half splits in the middle so that it follows both legs.
    for (i, sd) in SIDES {
        s.on(b::PANEL_FRONT[i], apron).grid(4, 5, false, Side::Cloth(0.010), |u, v| {
            let q = skirt.point(sd * (-0.12 + 1.02 * u), v * 0.72, 0.0);
            q + v3(q.x, 0.0, q.z).normalize() * 0.014
        });
    }
    s.on(b::TORSO, apron).grid(8, 4, false, Side::Cloth(0.010), |u, v| {
        let a = (u - 0.5) * (1.25 + 0.75 * v);
        v3(a.sin() * 0.186, (1.345 - 0.36 * v) * H, a.cos() * (0.140 + 0.010 * v) + 0.004)
    });
    s.band(14, 0.030, |a| v3(a.sin() * 0.180, 1.0 * H, a.cos() * 0.145));

    head(&mut s, Face { skin, dark: shade, shade: [0.017, 0.007], gaunt: 0.5, width: 1.0 }, H);
    brows(&mut s, shade, H, 0.004);
    // Kerchief tied under the chin, its point falling on the back.
    let c = v3(0.0, 1.645 * H, 0.014);
    s.on(b::HEAD, scarf).grid(18, 7, true, Side::Cloth(0.010), |u, v| {
        let a = u * TAU;
        let front = a.cos().max(0.0).powf(1.5);
        // From the crown down to the face opening in front and the nape behind.
        let low = 2.30 - 1.25 * front;
        let t = v * low;
        let crease = 1.0 + 0.025 * (a * 7.0 + v * 3.0).sin() * v;
        c + v3(a.sin() * t.sin() * 0.098, t.cos() * 0.128, a.cos() * t.sin() * 0.120) * crease
    });
    s.limb(9, 5, &[
        [0.0, c.y - 0.010, -0.066, 0.086, 0.046],
        [0.0, c.y - 0.090, -0.074, 0.100, 0.042],
        [0.0, c.y - 0.165, -0.100, 0.082, 0.020],
        [0.0, c.y - 0.250, -0.122, 0.010, 0.006],
    ]);
    for e in [-1.0_f32, 1.0] {
        s.limb(6, 4, &[
            [0.090 * e, c.y + 0.010, 0.030, 0.012, 0.034],
            [0.078 * e, c.y - 0.078, 0.044, 0.012, 0.032],
            [0.014 * e, c.y - 0.142, 0.070, 0.012, 0.022],
        ]);
        s.spike(v3(0.0, c.y - 0.142, 0.082), v3(0.034 * e, c.y - 0.165, 0.102), v3(0.050 * e, c.y - 0.225, 0.106), 0.017);
    }
    glasses(&mut s, H, "opt_glasses", 0.025);
    belongings(&mut s);
    s.finish(true)
}

fn tram_driver() -> (MeshAsset, CharacterRig) {
    let uniform = mat("uniform", 0.20, 1);
    let trouser = mat("trousers", 0.15, 2);
    let leather = mat("leather", 0.09, 3);
    let metal = mat("buttons", 0.74, 4);
    let skin = mat("skin", 0.60, 5);
    let shade = mat("shade", 0.06, 6);
    let shirt = mat("shirt", 0.66, 7);
    const H: f32 = 0.985;

    let mut s = Sculptor::new("tram_driver", human_pivots(H, 0.190, 0.096));
    street_legs(&mut s, H, trouser, leather, 0.086, 0.055);
    hips(&mut s, trouser, H, 0.164);
    trunk(&mut s, uniform, H, [0.178, 0.170, 0.190, 0.198], 0.76);
    arms(&mut s, uniform, uniform, 0.062, 0.048, 1.08);
    for i in 0..2 {
        mitt(&mut s, i, skin, 1.0);
        // Pale ring on the cuff.
        let (e, w) = (s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
        let (a, c) = (e.lerp(w, 0.76), e.lerp(w, 0.81));
        s.on(b::FOREARM[i], metal).limb(8, 1, &[
            [a.x, a.y, a.z, 0.0515, 0.0555],
            [c.x, c.y, c.z, 0.0515, 0.0555],
        ]);
    }
    // Skirt of the jacket, below the belt.
    s.on(b::TORSO, uniform).grid(16, 3, true, Side::Cloth(0.012), |u, v| {
        let a = u * TAU;
        let k = 1.0 + 0.10 * v + 0.012 * (a * 4.0).sin();
        v3(a.sin() * 0.180 * k, (1.0 - 0.115 * v) * H, a.cos() * 0.140 * k)
    });
    s.on(b::TORSO, leather).band(16, 0.044, |a| v3(a.sin() * 0.186, 1.005 * H, a.cos() * 0.146));
    // Shirt, tie, lapels and two rows of buttons.
    let chest = |x: f32, y: f32, out: f32| {
        let k = ((y - 1.33) / 0.13).clamp(0.0, 1.0);
        let z = 0.149 - 0.058 * k * k * (3.0 - 2.0 * k) - 0.9 * x * x;
        v3(x, y * H, z + out)
    };
    s.on(b::TORSO, shirt).grid(2, 3, false, Side::Cloth(0.005), |u, v| {
        chest((u - 0.5) * 0.120 * (1.0 - v), 1.468 - 0.150 * v, 0.004)
    });
    s.on(b::TORSO, leather).grid(2, 3, false, Side::Cloth(0.006), |u, v| {
        chest((u - 0.5) * 0.026 * (1.0 - 0.6 * (v - 0.7).abs()), 1.462 - 0.140 * v, 0.010)
    });
    for e in [-1.0_f32, 1.0] {
        s.on(b::TORSO, uniform).grid(2, 4, false, Side::Cloth(0.010), |u, v| {
            let inner = 0.062 * (1.0 - v);
            chest(e * (inner + u * 0.060 * (1.0 - 0.8 * v)), 1.470 - 0.165 * v, 0.012 + 0.006 * u)
        });
        for y in [1.270_f32, 1.185, 1.100] {
            s.on(b::TORSO, metal).ball(6, 3, chest(0.052 * e, y, 0.004), v3(0.010, 0.010, 0.006), Quat::IDENTITY);
        }
    }
    s.on(b::TORSO, uniform);
    ruff(&mut s, b::TORSO, uniform, v3(0.0, 1.462 * H, -0.008), [0.076, 0.072], 0.016, 0.0);
    // Conductor's bag.
    strap(&mut s, leather, 1.0, H, [0.204, 0.158], 0.165);
    let at = v3(-0.212, 0.90, 0.035);
    let turn = Quat::from_rotation_y(-1.25);
    s.cuboid(at, v3(0.078, 0.062, 0.030), turn);
    s.cuboid(at + v3(-0.006, 0.026, 0.0), v3(0.082, 0.040, 0.034), turn);
    s.on(b::TORSO, metal).cuboid(at + turn * v3(0.0, -0.016, 0.036), v3(0.012, 0.010, 0.004), turn);

    head(&mut s, Face { skin, dark: shade, shade: [0.018, 0.0075], gaunt: 0.7, width: 0.99 }, H);
    brows(&mut s, shade, H, 0.006);
    let c = v3(0.0, 1.645 * H, 0.016);
    // Moustache, cropped hair, peaked cap.
    for e in [-1.0_f32, 1.0] {
        s.on(b::HEAD, shade).ball(7, 3, c + v3(0.021 * e, -0.046, 0.108), v3(0.025, 0.010, 0.012), Quat::from_rotation_z(-0.22 * e));
    }
    s.on(b::HEAD, shade).blob(12, 8, |d| c + d * v3(0.084, 0.108, 0.106) * if d.z < 0.25 && d.y > -0.35 { 1.0 } else { 0.80 });
    let cap = c + v3(0.0, 0.062, 0.0);
    let lean = Quat::from_rotation_x(0.06);
    s.on(b::HEAD, uniform).grid(18, 6, true, Side::Out, |u, v| {
        let a = u * TAU;
        let st = [[0.094_f32, 0.0], [0.097, 0.044], [0.124, 0.072], [0.118, 0.090], [0.060, 0.096], [0.001, 0.092], [0.001, 0.092]];
        let [r, y] = st[(v * 6.0).round() as usize];
        cap + lean * v3(a.sin() * r, y + 0.016 * a.cos() * (r / 0.12), a.cos() * r * 1.17)
    });
    s.on(b::HEAD, leather).grid(10, 2, false, Side::Cloth(0.006), |u, v| {
        let a = (u - 0.5) * 2.1;
        cap + lean * v3(a.sin() * (0.097 + 0.012 * v), 0.006 - 0.022 * v, a.cos() * (0.113 + 0.050 * v))
    });
    s.on(b::HEAD, metal).ball(7, 3, cap + v3(0.0, 0.050, 0.122), v3(0.015, 0.017, 0.007), Quat::IDENTITY);
    glasses(&mut s, H, "opt_glasses", 0.024);
    scarf(&mut s, H);
    belongings(&mut s);
    s.finish(true)
}

fn teenager() -> (MeshAsset, CharacterRig) {
    let jacket = mat("jacket", 0.40, 1);
    let hoodie = mat("hoodie", 0.23, 2);
    let jeans = mat("jeans", 0.32, 3);
    let shoe = mat("trainers", 0.58, 4);
    let skin = mat("skin", 0.64, 5);
    let dark = mat("hair", 0.08, 6);
    let pack = mat("pack", 0.16, 7);
    const H: f32 = 0.93;

    let mut p = human_pivots(H, 0.162, 0.080);
    p[b::HEAD] = v3(0.0, 1.525 * H, 0.004);
    let mut s = Sculptor::new("teenager", p);
    street_legs(&mut s, H, jeans, shoe, 0.070, 0.047);
    hips(&mut s, jeans, H, 0.138);
    trunk(&mut s, hoodie, H, [0.142, 0.134, 0.150, 0.162], 0.76);
    arms(&mut s, jacket, jacket, 0.054, 0.042, 1.12);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.90);
    }
    // Short open jacket over the hoodie.
    s.on(b::TORSO, jacket).grid(16, 6, false, Side::Cloth(0.014), |u, v| {
        let a = 0.42 + (TAU - 0.84) * u;
        let y = 0.945 + 0.480 * v;
        let k = ((y - 1.32) / 0.12).clamp(0.0, 1.0);
        let puff = 0.007 * (v * PI * 4.0).sin().abs();
        let r = 0.166 + 0.016 * ((y - 1.0) / 0.3).clamp(0.0, 1.0) - 0.055 * k * k + puff;
        v3(a.sin() * r, y * H, a.cos() * (r * 0.80) + 0.002)
    });
    for e in [-1.0_f32, 1.0] {
        // Drawstrings.
        s.on(b::TORSO, shoe).rod(v3(0.030 * e, 1.420 * H, 0.098), v3(0.034 * e, 1.270 * H, 0.134), 0.004, 0.004);
        // Pack straps.
        s.on(b::TORSO, pack).limb(5, 6, &[
            [0.090 * e, 1.330 * H, -0.142, 0.018, 0.006],
            [0.092 * e, 1.448 * H, -0.070, 0.018, 0.006],
            [0.098 * e, 1.450 * H, 0.020, 0.018, 0.006],
            [0.112 * e, 1.330 * H, 0.126, 0.018, 0.006],
            [0.150 * e, 1.160 * H, 0.090, 0.014, 0.006],
            [0.150 * e, 1.120 * H, -0.080, 0.012, 0.006],
        ]);
    }
    let soft = |d: Vec3, c: Vec3, r: Vec3| {
        let q = d.abs().max_element().max(1e-3);
        c + d.lerp(d / q, 0.55) * r
    };
    s.on(b::TORSO, pack).blob(12, 8, |d| soft(d, v3(0.0, 1.20 * H, -0.205), v3(0.112, 0.160, 0.064)));
    s.blob(9, 6, |d| soft(d, v3(0.0, 1.115 * H, -0.268), v3(0.080, 0.062, 0.024)));

    head(&mut s, Face { skin, dark, shade: [0.019, 0.0085], gaunt: 0.2, width: 0.96 }, H);
    brows(&mut s, dark, H, 0.004);
    let c = v3(0.0, 1.645 * H, 0.018);
    // Hood up, a dark fringe under it.
    s.on(b::HEAD, hoodie).grid(18, 7, true, Side::Cloth(0.012), |u, v| {
        let a = u * TAU;
        let front = a.cos().max(0.0).powf(1.2);
        let t = v * (2.35 - 1.20 * front);
        let lip = 1.0 + 0.05 * front * v;
        // Past the widest point the cloth hangs instead of closing under the skull.
        let r = if t < 1.4 { t.sin() } else { 0.985 - 0.10 * (t - 1.4) };
        c + v3(a.sin() * r * 0.106, t.cos() * 0.138 + 0.004 - 0.055 * (t - 1.4).max(0.0), a.cos() * r * 0.122 + 0.010 * front * v) * lip
    });
    for (k, x) in [-0.050_f32, -0.024, 0.004, 0.032, 0.055].into_iter().enumerate() {
        let o = c + v3(x, 0.092 - 5.0 * x * x, 0.066);
        let drop = 0.052 + 0.024 * hash(k as i32, 83);
        s.on(b::HEAD, dark).spike(o, o + v3(0.006, -0.006, 0.034), o + v3(0.014, -drop, 0.030), 0.022);
    }
    ruff(&mut s, b::NECK, hoodie, v3(0.0, 1.452 * H, -0.006), [0.082, 0.080], 0.026, 0.10);
    glasses(&mut s, H, "opt_glasses", 0.026);
    belongings(&mut s);
    s.finish(true)
}

fn old_man() -> (MeshAsset, CharacterRig) {
    let coat = mat("overcoat", 0.29, 1);
    let scarf = mat("scarf", 0.55, 2);
    let trouser = mat("trousers", 0.19, 3);
    let boot = mat("boots", 0.12, 4);
    let skin = mat("skin", 0.63, 5);
    let shade = mat("shade", 0.06, 6);
    let white = mat("white_hair", 0.82, 7);
    let wood = mat("cane", 0.17, 8);
    let patch = mat("patch", 0.42, 9);
    const H: f32 = 0.955;

    let mut p = human_pivots(H, 0.166, 0.086);
    p[b::PROP[1]] = v3(-0.30, 0.0, 0.20);
    let mut s = Sculptor::new("old_man", p);
    street_legs(&mut s, H, trouser, boot, 0.070, 0.050);
    hips(&mut s, trouser, H, 0.142);
    trunk(&mut s, coat, H, [0.160, 0.156, 0.166, 0.168], 0.80);
    arms(&mut s, coat, coat, 0.055, 0.044, 1.18);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.94);
    }
    let skirt = Skirt {
        top: 1.02 * H,
        hem: 0.36,
        waist: [0.166, 0.136],
        flare: [0.228, 0.205],
        tatter: 0.05,
        folds: 6.0,
        seed: 12,
    };
    skirt.panels(&mut s, coat, 0.02);
    s.on(b::PANEL_FRONT[0], patch).grid(3, 3, false, Side::Cloth(0.010), |u, v| {
        let q = skirt.point(0.55 + 0.45 * u, 0.40 + 0.26 * v, 0.0);
        q + v3(q.x, 0.0, q.z).normalize() * 0.012
    });
    // Elbow patches, big buttons.
    for (i, _) in SIDES {
        let e = p[b::FOREARM[i]];
        s.on(b::FOREARM[i], patch).ball(7, 4, e + v3(0.0, -0.010, -0.030), v3(0.034, 0.046, 0.026), Quat::IDENTITY);
    }
    for y in [1.30_f32, 1.20, 1.10] {
        s.on(b::TORSO, shade).ball(6, 3, v3(0.022, y * H, 0.137), v3(0.012, 0.012, 0.006), Quat::IDENTITY);
    }
    // Knitted scarf, one end down the chest.
    ruff(&mut s, b::NECK, scarf, v3(0.0, 1.462 * H, 0.000), [0.082, 0.082], 0.030, 0.06);
    s.on(b::TORSO, scarf).grid(3, 6, false, Side::Cloth(0.016), |u, v| {
        let y = 1.440 - 0.300 * v;
        let k = ((y - 1.33) / 0.12).clamp(0.0, 1.0);
        v3(-0.085 + 0.066 * u + 0.012 * (v * 5.0).sin(), y * H, 0.146 - 0.030 * k)
    });

    head(&mut s, Face { skin, dark: shade, shade: [0.018, 0.0075], gaunt: 1.5, width: 0.95 }, H);
    brows(&mut s, white, H, 0.007);
    let c = v3(0.0, 1.645 * H, 0.016);
    // Bald on top, hair round the back and over the ears.
    s.on(b::HEAD, white).blob(16, 10, |d| {
        let grows = d.z < 0.30 && (-0.75..0.36).contains(&d.y);
        let k = if grows { 1.06 + 0.07 * (d.x * 17.0 + d.y * 23.0).sin() * (d.z * 19.0).cos() } else { 0.76 };
        c + d * v3(0.084, 0.114, 0.104) * k
    });
    for k in 0..12 {
        let a = PI + (k as f32 / 11.0 - 0.5) * 3.5;
        let d = v3(a.sin(), 0.0, a.cos());
        let o = c + d * v3(0.078, 0.0, 0.096) + Vec3::Y * (0.045 - 0.085 * hash(k, 91));
        let side = v3(d.z, 0.0, -d.x) * (hash(k, 92) - 0.5) * 0.05;
        s.spike(o, o + d * 0.022 + side * 0.5, o + d * 0.026 + side - Vec3::Y * 0.050, 0.020);
    }
    beard(&mut s, white, H, 0.075);

    // Crook-handled cane.
    let g = p[b::PROP[1]];
    s.on(b::PROP[1], wood).limb(6, 3, &[
        [g.x, 0.012, g.z, 0.010, 0.010],
        [g.x, 0.45, g.z, 0.011, 0.011],
        [g.x, 0.815, g.z, 0.013, 0.013],
    ]);
    s.limb(6, 4, &[
        [g.x, 0.832, g.z - 0.062, 0.012, 0.012],
        [g.x, 0.846, g.z - 0.02, 0.014, 0.014],
        [g.x, 0.846, g.z + 0.030, 0.014, 0.014],
        [g.x, 0.828, g.z + 0.056, 0.012, 0.012],
    ]);
    glasses(&mut s, H, "opt_glasses", 0.023);
    belongings(&mut s);
    s.finish(true)
}

fn village_trader() -> (MeshAsset, CharacterRig) {
    let coat = mat("sheepskin", 0.38, 1);
    let fur = mat("fleece", 0.60, 2);
    let leather = mat("leather", 0.13, 3);
    let trouser = mat("trousers", 0.21, 4);
    let skin = mat("skin", 0.55, 5);
    let shade = mat("hair", 0.10, 6);
    let bell = mat("bells", 0.80, 7);
    let sack = mat("sack", 0.48, 8);
    const H: f32 = 1.0;

    let mut s = Sculptor::new("village_trader", human_pivots(H, 0.196, 0.098));
    legs(&mut s, H, trouser, leather, 0.086, 0.058);
    hips(&mut s, trouser, H, 0.166);
    trunk(&mut s, coat, H, [0.186, 0.176, 0.196, 0.204], 0.78);
    arms(&mut s, coat, coat, 0.067, 0.052, 1.12);
    for i in 0..2 {
        mitt(&mut s, i, skin, 1.04);
        let (e, w) = (s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
        let (a, c) = (e.lerp(w, 0.80), e.lerp(w, 0.95));
        s.on(b::FOREARM[i], fur).limb(8, 1, &[
            [a.x, a.y, a.z, 0.062, 0.067],
            [c.x, c.y, c.z, 0.062, 0.067],
        ]);
    }
    let skirt = Skirt {
        top: 1.0,
        hem: 0.33,
        waist: [0.188, 0.148],
        flare: [0.272, 0.240],
        tatter: 0.07,
        folds: 5.0,
        seed: 8,
    };
    skirt.panels(&mut s, coat, 0.12);
    // Fleece turned out along both front edges and at the neck.
    for (i, sd) in SIDES {
        s.on(b::PANEL_FRONT[i], fur).limb(5, 6, &{
            let q = |v: f32| {
                let q = skirt.point(sd * 0.15, v, 0.0);
                [q.x, q.y, q.z + 0.008, 0.024, 0.016]
            };
            [q(0.02), q(0.33), q(0.66), q(0.95)]
        });
    }
    s.on(b::TORSO, fur).limb(6, 5, &[
        [0.012, 1.00, 0.150, 0.026, 0.012],
        [0.012, 1.20, 0.160, 0.026, 0.014],
        [0.010, 1.36, 0.140, 0.030, 0.014],
        [0.0, 1.44, 0.092, 0.030, 0.014],
    ]);
    ruff(&mut s, b::TORSO, fur, v3(0.0, 1.455, -0.012), [0.104, 0.094], 0.038, 0.16);
    s.on(b::TORSO, leather).band(16, 0.056, |a| v3(a.sin() * 0.196, 1.0, a.cos() * 0.158));
    s.cuboid(v3(0.0, 1.0, 0.164), v3(0.028, 0.032, 0.006), Quat::IDENTITY);
    strap(&mut s, leather, -1.0, H, [0.212, 0.166], 0.170);
    // Trade sack on the left hip, bedroll across the back.
    s.on(b::TORSO, sack).blob(10, 7, |d| {
        let k = 1.0 + 0.10 * (d.x * 7.0 + d.y * 5.0).sin();
        v3(0.232, 0.905, -0.010) + d * v3(0.062, 0.110, 0.088) * k
    });
    s.blob(9, 8, |d| v3(0.0, 1.300, -0.200) + v3(d.y, d.z, d.x) * v3(0.190, 0.060, 0.058));
    for x in [-0.095_f32, 0.095] {
        s.on(b::TORSO, leather).band(8, 0.001, |a| v3(x, 1.300 + a.cos() * 0.057, -0.200 + a.sin() * 0.055));
        s.limb(5, 8, &[
            [x, 1.245, -0.150, 0.010, 0.005],
            [x, 1.238, -0.215, 0.010, 0.005],
            [x, 1.300, -0.260, 0.010, 0.005],
            [x, 1.362, -0.205, 0.010, 0.005],
            [x, 1.410, -0.100, 0.010, 0.005],
        ]);
    }

    // Small bells sewn on the coat: the villages listen for things that move without a sound.
    let ding = |s: &mut Sculptor, bone: usize, q: Vec3| {
        let out = v3(q.x, 0.0, q.z).normalize() * 0.014;
        s.on(bone, bell).grid(6, 3, true, Side::Out, |u, v| {
            let a = u * TAU;
            let r = [0.004_f32, 0.0115, 0.0130, 0.0185][(v * 3.0).round() as usize];
            q + out + v3(a.sin() * r, 0.016 - 0.036 * v, a.cos() * r)
        });
    };
    for (i, sd) in SIDES {
        for (a, v) in [(0.45_f32, 0.52_f32), (0.95, 0.60), (1.45, 0.52), (0.62, 0.88), (1.15, 0.90)] {
            ding(&mut s, b::PANEL_FRONT[i], skirt.point(sd * a, v, 0.0));
        }
        for (a, v) in [(2.05_f32, 0.55_f32), (2.65, 0.62), (2.30, 0.88), (2.95, 0.90)] {
            ding(&mut s, b::PANEL_BACK[i], skirt.point(sd * a, v, 0.0));
        }
        for (a, y) in [(0.55_f32, 1.31_f32), (0.75, 1.10)] {
            ding(&mut s, b::TORSO, v3(sd * a.sin() * 0.204, y, a.cos() * 0.162));
        }
    }

    head(&mut s, Face { skin, dark: shade, shade: [0.019, 0.008], gaunt: 0.8, width: 1.02 }, H);
    brows(&mut s, shade, H, 0.007);
    beard(&mut s, shade, H, 0.045);
    hair(&mut s, b::HEAD, shade, v3(0.0, 1.649, 0.014), v3(0.093, 0.124, 0.115), 28, 0.085, v3(0.1, -0.35, -0.9));
    belongings(&mut s);
    s.finish(true)
}

/// Things people take into their hands now and then. Each is modelled around the pivot of the
/// `HELD` bone and shows only while the animator says so.
fn belongings(s: &mut Sculptor) {
    cup(s);
    phone(s);
    broom(s);
    newspaper(s);
    bag(s);
}

pub(super) fn cup(s: &mut Sculptor) {
    let g = s.p[b::HELD[1]];
    // Thick café cup: straight sides, open top, a handle towards the fingers.
    s.on(b::HELD[1], mat("held_cup", 0.84, 50)).grid(10, 5, true, Side::Cloth(0.003), |u, v| {
        let a = u * TAU;
        let [r, y] = [[0.004_f32, -0.044], [0.026, -0.044], [0.034, -0.030], [0.036, 0.044], [0.031, 0.040], [0.004, 0.030]]
            [(v * 5.0).round() as usize];
        g + v3(a.sin() * r, y, a.cos() * r)
    });
}

pub(super) fn phone(s: &mut Sculptor) {
    let g = s.p[b::HELD[1]];
    let m = mat("held_phone", 0.10, 51);
    s.on(b::HELD[1], m).cuboid(g + v3(0.0, 0.035, 0.0), v3(0.036, 0.074, 0.005), Quat::IDENTITY);
    // The lit screen faces its owner.
    s.on(b::HELD[1], mat("held_phone_screen", 0.92, 52)).cuboid(
        g + v3(0.0, 0.036, -0.0052),
        v3(0.032, 0.066, 0.001),
        Quat::IDENTITY,
    );
}

pub(super) fn broom(s: &mut Sculptor) {
    let g = s.p[b::HELD[1]];
    let m = mat("held_broom", 0.34, 53);
    s.on(b::HELD[1], m).rod(g + v3(0.0, -0.70, 0.0), g + v3(0.0, 0.55, 0.0), 0.013, 0.012);
    s.cuboid(g + v3(0.0, -0.715, 0.0), v3(0.120, 0.022, 0.022), Quat::IDENTITY);
    s.grid(9, 2, true, Side::Out, |u, v| {
        let a = u * TAU;
        let ragged = 0.012 * hash((u * 9.0).round() as i32, 17) * v;
        g + v3(a.sin() * (0.116 + 0.034 * v), -0.735 - 0.165 * v + ragged, a.cos() * (0.020 + 0.022 * v))
    });
}

fn newspaper(s: &mut Sculptor) {
    let g = s.p[b::HELD[0]];
    // Two open pages with a fold, held by the edges.
    let page = |u: f32, v: f32, out: f32| {
        let x = (u - 0.5) * 0.52;
        g + v3(x, 0.17 - 0.38 * v, 0.040 - 0.16 * x.abs() + 0.010 * (v * 5.0 + u * 7.0).sin() + out)
    };
    s.on(b::HELD[0], mat("held_paper", 0.78, 54)).grid(6, 3, false, Side::Cloth(0.003), |u, v| page(u, v, 0.0));
    let print = mat("held_paper_print", 0.24, 55);
    for (u, v, w, h) in [(0.06, 0.07, 0.38, 0.07), (0.56, 0.07, 0.38, 0.05), (0.56, 0.20, 0.17, 0.28), (0.08, 0.66, 0.36, 0.05)] {
        for out in [0.0035_f32, -0.0065] {
            s.on(b::HELD[0], print).grid(2, 1, false, Side::Cloth(0.001), |a, c| page(u + w * a, v + h * c, out));
        }
    }
}

fn bag(s: &mut Sculptor) {
    let g = s.p[b::HELD[0]];
    // Full shopping bag hanging from the fist, with something leafy looking out.
    s.on(b::HELD[0], mat("held_bag", 0.66, 56)).grid(10, 5, true, Side::Cloth(0.004), |u, v| {
        let a = u * TAU;
        let sq = 1.0 / a.sin().abs().max(a.cos().abs()).powf(0.7);
        let k = 0.86 + 0.20 * (v * PI).sin() + 0.03 * (a * 3.0 + v * 6.0).sin();
        let shut = if v > 0.99 { 0.02 } else { 1.0 };
        g + v3(a.sin() * 0.060 * sq * k * shut, -0.150 - 0.245 * v.min(0.92), a.cos() * 0.125 * sq * k * shut)
    });
    for e in [-1.0_f32, 1.0] {
        s.limb(5, 5, &[
            [g.x + 0.045 * e, g.y - 0.165, g.z - 0.060, 0.004, 0.009],
            [g.x + 0.012 * e, g.y - 0.020, g.z - 0.032, 0.004, 0.009],
            [g.x + 0.008 * e, g.y - 0.004, g.z, 0.004, 0.009],
            [g.x + 0.012 * e, g.y - 0.020, g.z + 0.032, 0.004, 0.009],
            [g.x + 0.045 * e, g.y - 0.165, g.z + 0.060, 0.004, 0.009],
        ]);
    }
    let green = mat("held_bag_greens", 0.40, 57);
    for k in 0..4 {
        let k = k as f32;
        let o = g + v3(0.012 * (k - 1.5), -0.170, 0.050 + 0.014 * k);
        s.on(b::HELD[0], green).spike(o, o + v3(0.0, 0.070, 0.010), o + v3(0.020 * (k - 1.5), 0.110, 0.030 + 0.010 * k), 0.014);
    }
}

fn tray(s: &mut Sculptor) {
    let g = s.p[b::HELD[1]];
    s.on(b::HELD[1], mat("held_tray", 0.52, 58)).grid(16, 4, true, Side::Cloth(0.004), |u, v| {
        let a = u * TAU;
        let [r, y] = [[0.004_f32, 0.020], [0.120, 0.020], [0.165, 0.021], [0.176, 0.034], [0.180, 0.034]][(v * 4.0).round() as usize];
        g + v3(a.sin() * r, y, a.cos() * r)
    });
    let ware = mat("held_tray_cups", 0.86, 59);
    for (x, z) in [(0.070_f32, 0.030_f32), (-0.060, 0.055), (-0.010, -0.075)] {
        s.on(b::HELD[1], ware).limb(8, 2, &[
            [g.x + x, g.y + 0.028, g.z + z, 0.026, 0.026],
            [g.x + x, g.y + 0.090, g.z + z, 0.034, 0.034],
        ]);
    }
}

/// Hair and hats that one crowd model can wear. Every person gets one of them.
#[derive(Clone, Copy)]
enum Top {
    Crop,
    Messy,
    Balding,
    Bob,
    Bun,
    Ponytail,
    Long,
    Beanie,
    FlatCap,
}

const HAIR: [&str; 4] = ["alt0_hair", "alt1_hair", "alt2_hair", "alt3_hair"];
const WOOL: [&str; 4] = ["alt0_wool", "alt1_wool", "alt2_wool", "alt3_wool"];

/// `slot` tells the alternatives apart; a character with a single style still uses slot 0.
fn top(s: &mut Sculptor, h: f32, slot: usize, kind: Top, tone: f32) {
    let c = v3(0.0, 1.645 * h, 0.018);
    let m = mat(HAIR[slot], tone, 30 + slot as u32);
    let wool = mat(WOOL[slot], 0.36, 34 + slot as u32);
    // Close-fitting hair that leaves the face free down to `low` (in head radii) at the back.
    let cap = |s: &mut Sculptor, r: Vec3, low: f32| {
        s.on(b::HEAD, m).blob(14, 10, |d| {
            let t = ((0.45 - d.z) / 0.9).clamp(0.0, 1.0);
            // The line above the forehead is uneven, as hair is.
            let edge = 0.48 + (low - 0.48) * t + 0.07 * (d.x * 9.0 + 0.6).sin() * (1.0 - t);
            let grows = d.y > edge;
            let k = if grows { 1.0 + 0.030 * (d.x * 21.0 + d.y * 11.0).sin() } else { 0.77 };
            c + d * r * k
        });
    };
    let fringe = |s: &mut Sculptor, side: f32| {
        for x in [-0.048_f32, -0.018, 0.014, 0.046] {
            let o = c + v3(x, 0.100 - 5.0 * x * x, 0.066);
            s.on(b::HEAD, m).spike(o, o + v3(0.012 * side, -0.004, 0.034), o + v3(0.034 * side, -0.044, 0.030), 0.023);
        }
    };
    match kind {
        Top::Crop => hair(s, b::HEAD, m, c, v3(0.087, 0.118, 0.110), 46, 0.034, v3(0.25, -0.15, 0.55)),
        Top::Messy => hair(s, b::HEAD, m, c, v3(0.090, 0.122, 0.112), 34, 0.070, v3(0.2, -0.65, -0.4)),
        Top::Balding => {
            s.on(b::HEAD, m).blob(14, 9, |d| {
                let grows = d.z < 0.30 && (-0.60..0.38).contains(&d.y);
                c + d * v3(0.087, 0.114, 0.106) * if grows { 1.03 + 0.03 * (d.x * 23.0).sin() } else { 0.76 }
            });
        }
        Top::Bob => {
            cap(s, v3(0.096, 0.126, 0.116), -0.45);
            fringe(s, 1.0);
            // Curtain from temple to temple.
            s.on(b::HEAD, m).grid(14, 4, false, Side::Cloth(0.018), |u, v| {
                let a = 0.95 + (TAU - 1.90) * u;
                let out = 1.0 + 0.10 * v - 0.10 * (v - 0.75).max(0.0);
                c + v3(a.sin() * 0.092 * out, 0.045 - 0.165 * v, a.cos() * 0.104 * out - 0.004)
            });
        }
        Top::Bun => {
            cap(s, v3(0.090, 0.123, 0.113), -0.42);
            s.on(b::HEAD, m).ball(9, 6, c + v3(0.0, 0.070, -0.112), v3(0.044, 0.042, 0.040), Quat::IDENTITY);
        }
        Top::Ponytail => {
            cap(s, v3(0.090, 0.123, 0.113), -0.40);
            fringe(s, -1.0);
            s.on(b::HEAD, m).limb(7, 5, &[
                [0.0, c.y + 0.050, -0.090, 0.024, 0.022],
                [0.0, c.y + 0.036, -0.138, 0.032, 0.030],
                [0.0, c.y - 0.070, -0.158, 0.032, 0.026],
                [0.0, c.y - 0.180, -0.146, 0.012, 0.010],
            ]);
        }
        Top::Long => {
            cap(s, v3(0.092, 0.124, 0.114), -0.45);
            s.on(b::HEAD, m).grid(14, 5, false, Side::Cloth(0.018), |u, v| {
                let a = 1.05 + (TAU - 2.10) * u;
                let wave = 0.006 * (a * 6.0 + v * 7.0).sin();
                c + v3(a.sin() * (0.090 + 0.022 * v + wave), 0.050 - 0.300 * v, a.cos() * (0.102 + wave) - 0.012 * v)
            });
        }
        Top::Beanie => {
            cap(s, v3(0.088, 0.112, 0.110), -0.42);
            s.on(b::HEAD, wool).grid(14, 5, true, Side::Cloth(0.010), |u, v| {
                let a = u * TAU;
                let [r, y] = [[0.106_f32, 0.022], [0.108, 0.060], [0.102, 0.072], [0.090, 0.116], [0.050, 0.146], [0.002, 0.150]]
                    [(v * 5.0).round() as usize];
                c + v3(a.sin() * r * 0.94, y + 0.014 * a.cos(), a.cos() * r * 1.08)
            });
        }
        Top::FlatCap => {
            cap(s, v3(0.088, 0.112, 0.110), -0.42);
            s.on(b::HEAD, wool).blob(14, 6, |d| {
                let y = if d.y > 0.0 { d.y * 0.052 } else { d.y * 0.020 };
                c + v3(d.x * 0.106, 0.084 + y + 0.018 * -d.z, d.z * 0.140 + 0.018)
            });
        }
    }
}

/// Round spectacles that only some people wear, unless `name` says otherwise.
fn glasses(s: &mut Sculptor, h: f32, name: &'static str, r: f32) {
    let c = v3(0.0, 1.645 * h + 0.012, 0.022);
    let m = mat(name, 0.07, 45);
    for e in [-1.0_f32, 1.0] {
        s.on(b::HEAD, m).grid(12, 3, true, Side::Out, |u, v| {
            let (a, t) = (u * TAU, v * TAU);
            let k = r + 0.0032 * t.cos();
            c + v3(0.036 * e + a.sin() * k, a.cos() * k, 0.101 + 0.0032 * t.sin())
        });
        s.rod(c + v3(0.066 * e, 0.004, 0.096), c + v3(0.087 * e, 0.006, 0.0), 0.0025, 0.0025);
    }
    s.rod(c + v3(-0.010, 0.004, 0.103), c + v3(0.010, 0.004, 0.103), 0.0028, 0.0028);
}

/// Scarf that only some of a model's owners wear.
fn scarf(s: &mut Sculptor, h: f32) {
    ruff(s, b::NECK, mat("opt_scarf", 0.52, 46), v3(0.0, 1.470 * h, 0.0), [0.084, 0.080], 0.028, 0.08);
}

/// Open jacket front: a band of cloth around the trunk that leaves `gap` free in front.
fn jacket(s: &mut Sculptor, m: Mat, h: f32, w: f32, deep: f32, from: f32, gap: f32) {
    s.on(b::TORSO, m).grid(16, 6, false, Side::Cloth(0.013), |u, v| {
        let a = gap + (TAU - 2.0 * gap) * u;
        let y = from + (1.430 - from) * v;
        let k = ((y - 1.32) / 0.12).clamp(0.0, 1.0);
        let r = w - 0.050 * k * k;
        v3(a.sin() * r, y * h, a.cos() * r * deep + 0.002)
    });
}

/// Keeps the cafe: a broad woman past fifty with rolled sleeves and a pencil in her hair.
fn barista() -> (MeshAsset, CharacterRig) {
    behind_the_counter("barista", false)
}

/// Waiter, baker, kitchen hand.
fn waiter() -> (MeshAsset, CharacterRig) {
    behind_the_counter("waiter", true)
}

fn behind_the_counter(name: &'static str, man: bool) -> (MeshAsset, CharacterRig) {
    let shirt = mat("shirt", 0.62, 1);
    let apron = mat("apron", 0.17, 2);
    let trouser = mat("trousers", 0.25, 3);
    let shoe = mat("shoes", 0.10, 4);
    let skin = mat("skin", 0.58, 5);
    let dark = mat("hair", 0.10, 6);
    let cloth = mat("towel", 0.80, 7);
    let h: f32 = if man { 1.0 } else { 0.95 };

    let mut s = Sculptor::new(name, human_pivots(h, if man { 0.176 } else { 0.168 }, 0.090));
    street_legs(&mut s, h, trouser, shoe, 0.076, 0.050);
    hips(&mut s, trouser, h, 0.150);
    trunk(&mut s, shirt, h, if man { [0.152, 0.146, 0.166, 0.178] } else { [0.164, 0.156, 0.172, 0.170] }, if man { 0.74 } else { 0.86 });
    // Sleeves rolled above the elbow, bare forearms.
    arms(&mut s, shirt, skin, 0.055, 0.038, 0.92);
    for i in 0..2 {
        mitt(&mut s, i, skin, 1.0);
        let e = s.p[b::FOREARM[i]];
        s.on(b::UPPER_ARM[i], shirt).ball(8, 4, e + v3(0.0, 0.030, 0.004), v3(0.056, 0.024, 0.058), Quat::IDENTITY);
    }
    for sd in [-1.0_f32, 1.0] {
        s.on(b::TORSO, shirt).grid(3, 2, false, Side::Cloth(0.008), |u, v| {
            v3(sd * (0.012 + 0.052 * u), (1.482 - 0.050 * v - 0.014 * u) * h, 0.078 + 0.030 * v)
        });
    }
    // Long dark apron with a bib and a pocket.
    s.on(b::TORSO, apron).grid(8, 5, false, Side::Cloth(0.010), |u, v| {
        let a = (u - 0.5) * (1.05 + 1.05 * v);
        v3(a.sin() * 0.176, 1.360 - 0.380 * v, a.cos() * 0.136 + 0.002)
    });
    s.band(14, 0.030, |a| v3(a.sin() * 0.162, 1.000, a.cos() * 0.122));
    for e in [-1.0_f32, 1.0] {
        s.limb(5, 4, &[
            [0.080 * e, 1.350, 0.124, 0.011, 0.004],
            [0.082 * e, 1.440, 0.080, 0.011, 0.004],
            [0.060 * e, 1.486, 0.000, 0.011, 0.004],
            [0.030 * e, 1.470, -0.062, 0.011, 0.004],
        ]);
    }
    let skirt = Skirt { top: 1.0, hem: 0.40, waist: [0.160, 0.122], flare: [0.200, 0.180], tatter: 0.0, folds: 4.0, seed: 2 };
    for (i, sd) in SIDES {
        s.on(b::PANEL_FRONT[i], apron);
        skirt.sheet(&mut s, -0.10 * sd, sd * 1.45, 9);
    }
    s.on(b::TORSO, shirt).grid(3, 2, false, Side::Cloth(0.006), |u, v| v3(-0.115 + 0.060 * u, 1.262 - 0.004 * v, 0.142));
    // Tea towel over the left shoulder.
    s.on(b::TORSO, cloth).grid(3, 7, false, Side::Cloth(0.008), |u, v| {
        let t = v * 2.0 - 1.0;
        v3(0.108 + 0.060 * u, 1.462 - 0.210 * t.abs().powf(1.6), 0.128 * t + 0.004 * (u * 9.0).sin())
    });
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 8), shade: [0.018, 0.0075], gaunt: 0.7, width: 0.97 }, h);
    brows(&mut s, if man { dark } else { mat("brow", 0.16, 9) }, h, if man { 0.0055 } else { 0.0040 });
    if man {
        beard(&mut s, mat("opt_beard", 0.10, 47), h, 0.010);
        // Undercut with a knot on the crown.
        let c = v3(0.0, 1.645 * h, 0.016);
        s.on(b::HEAD, mat(HAIR[0], 0.10, 30)).blob(14, 10, |d| c + d * v3(0.086, 0.121, 0.110) * if hairy(d) { 1.0 } else { 0.78 });
        s.ball(9, 6, c + v3(0.0, 0.128, -0.048), v3(0.036, 0.034, 0.036), Quat::IDENTITY);
        top(&mut s, h, 1, Top::Balding, 0.24);
        top(&mut s, h, 2, Top::FlatCap, 0.16);
    } else {
        // Grey hair pinned up, reading glasses pushed into it, a pencil through the knot.
        top(&mut s, h, 0, Top::Bun, 0.27);
        let c = v3(0.0, 1.645 * h, 0.018);
        for e in [-1.0_f32, 1.0] {
            s.on(b::HEAD, mat("shade", 0.06, 8)).grid(10, 3, true, Side::Out, |u, v| {
                let (a, t) = (u * TAU, v * TAU);
                let k = 0.021 + 0.003 * t.cos();
                c + v3(0.030 * e + a.sin() * k, 0.104 + a.cos() * k * 0.8, 0.080 - a.cos() * k * 0.6 + 0.003 * t.sin())
            });
            s.ball(6, 4, c + v3(0.083 * e, -0.040, -0.004), v3(0.008, 0.008, 0.008), Quat::IDENTITY);
        }
        s.on(b::HEAD, cloth).rod(c + v3(-0.075, 0.095, -0.118), c + v3(0.070, 0.050, -0.116), 0.0045, 0.0045);
    }
    belongings(&mut s);
    // Wiping cloth.
    let g = s.p[b::HELD[1]];
    s.on(b::HELD[1], mat("held_rag", 0.80, 61)).blob(9, 5, |d| {
        g + d * v3(0.085, 0.016, 0.065) * (1.0 + 0.16 * (d.x * 9.0 + d.z * 7.0).sin()) - Vec3::Y * 0.018
    });
    s.finish(true)
}

fn waitress() -> (MeshAsset, CharacterRig) {
    let dress = mat("dress", 0.20, 1);
    let apron = mat("apron_white", 0.84, 2);
    let tights = mat("tights", 0.13, 3);
    let shoe = mat("shoes", 0.09, 4);
    let skin = mat("skin", 0.64, 5);
    const H: f32 = 0.955;

    let mut s = Sculptor::new("waitress", human_pivots(H, 0.156, 0.080));
    street_legs(&mut s, H, tights, shoe, 0.066, 0.040);
    hips(&mut s, dress, H, 0.152);
    trunk(&mut s, dress, H, [0.150, 0.124, 0.150, 0.158], 0.78);
    arms(&mut s, dress, skin, 0.047, 0.034, 0.92);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.90);
        let e = s.p[b::FOREARM[i]];
        s.on(b::UPPER_ARM[i], apron).ball(8, 4, e + v3(0.0, 0.026, 0.004), v3(0.048, 0.016, 0.050), Quat::IDENTITY);
    }
    let skirt = Skirt { top: 1.02 * H, hem: 0.52, waist: [0.136, 0.110], flare: [0.232, 0.215], tatter: 0.0, folds: 9.0, seed: 31 };
    skirt.panels(&mut s, dress, -0.10);
    for (i, sd) in SIDES {
        s.on(b::PANEL_FRONT[i], apron).grid(4, 4, false, Side::Cloth(0.008), |u, v| {
            let q = skirt.point(sd * (-0.10 + 0.85 * u), v * (0.66 - 0.16 * u * u), 0.0);
            q + v3(q.x, 0.0, q.z).normalize() * 0.012
        });
    }
    s.on(b::TORSO, apron).band(14, 0.036, |a| v3(a.sin() * 0.138, 1.035 * H, a.cos() * 0.112));
    // Bow behind, white collar in front.
    for e in [-1.0_f32, 1.0] {
        s.ball(7, 4, v3(0.048 * e, 1.030 * H, -0.122), v3(0.046, 0.026, 0.014), Quat::from_rotation_z(0.25 * e));
        s.grid(3, 2, false, Side::Cloth(0.007), |u, v| {
            v3(e * (0.008 + 0.056 * u), (1.480 - 0.052 * v - 0.014 * u) * H, 0.074 + 0.028 * v)
        });
    }
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 8), shade: [0.019, 0.008], gaunt: 0.3, width: 0.94 }, H);
    brows(&mut s, mat("brow", 0.12, 9), H, 0.0035);
    top(&mut s, H, 0, Top::Bun, 0.16);
    top(&mut s, H, 1, Top::Ponytail, 0.10);
    top(&mut s, H, 2, Top::Bob, 0.24);
    belongings(&mut s);
    tray(&mut s);
    s.finish(true)
}

/// The hero's friend: a cloud of curls, round glasses and a scarf that is far too long.
fn cafe_friend() -> (MeshAsset, CharacterRig) {
    let bomber = mat("bomber", 0.42, 1);
    let knit = mat("knit", 0.15, 2);
    let tee = mat("shirt", 0.74, 3);
    let jeans = mat("jeans", 0.18, 4);
    let shoe = mat("trainers", 0.70, 5);
    let skin = mat("skin", 0.44, 6);
    let curls = mat("hair", 0.07, 7);
    let wool = mat("scarf", 0.80, 8);
    let stripe = mat("scarf_stripes", 0.16, 9);
    const H: f32 = 0.995;

    let mut s = Sculptor::new("cafe_friend", human_pivots(H, 0.172, 0.084));
    street_legs(&mut s, H, jeans, shoe, 0.066, 0.046);
    hips(&mut s, jeans, H, 0.138);
    trunk(&mut s, tee, H, [0.142, 0.138, 0.154, 0.168], 0.74);
    arms(&mut s, bomber, bomber, 0.064, 0.052, 0.98);
    for i in 0..2 {
        mitt(&mut s, i, skin, 1.0);
        let (e, w) = (s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
        let (a, c) = (e.lerp(w, 0.84), e.lerp(w, 0.97));
        s.on(b::FOREARM[i], knit).limb(8, 1, &[[a.x, a.y, a.z, 0.044, 0.047], [c.x, c.y, c.z, 0.036, 0.040]]);
    }
    jacket(&mut s, bomber, H, 0.190, 0.80, 0.990, 0.42);
    s.on(b::TORSO, knit).grid(16, 1, false, Side::Cloth(0.012), |u, v| {
        let a = 0.42 + (TAU - 0.84) * u;
        v3(a.sin() * (0.172 + 0.012 * v), 0.955 + 0.050 * v, a.cos() * (0.138 + 0.012 * v))
    });

    // Scarf: two turns and two unequal tails with stripes.
    ruff(&mut s, b::NECK, wool, v3(0.0, 1.450, 0.004), [0.092, 0.088], 0.036, 0.07);
    ruff(&mut s, b::NECK, wool, v3(0.0, 1.496, 0.000), [0.080, 0.078], 0.028, 0.09);
    let tail = |x: f32, len: f32, u: f32, v: f32, out: f32| {
        let y = 1.440 - len * v;
        let k = ((y - 1.33) / 0.12).clamp(0.0, 1.0);
        v3(x + 0.084 * (u - 0.5) + 0.010 * (v * 6.0).sin(), y, 0.164 - 0.034 * k + out)
    };
    for (x, len) in [(0.052_f32, 0.620_f32), (-0.040, 0.360)] {
        s.on(b::TORSO, wool).grid(2, 7, false, Side::Cloth(0.014), |u, v| tail(x, len, u, v, 0.0));
        let n = (len / 0.09) as i32;
        for k in 1..=n {
            let v0 = k as f32 / (n as f32 + 0.6);
            s.on(b::TORSO, stripe).grid(2, 1, false, Side::Cloth(0.002), |u, v| tail(x, len, u, v0 + 0.030 / len * v, 0.0085));
        }
    }

    head(&mut s, Face { skin, dark: mat("shade", 0.05, 10), shade: [0.018, 0.0075], gaunt: 0.4, width: 0.98 }, H);
    brows(&mut s, curls, H, 0.005);
    glasses(&mut s, H, "glasses", 0.027);
    // Curls: a big soft cloud of overlapping balls.
    let c = v3(0.0, 1.645 * H + 0.030, -0.006);
    s.on(b::HEAD, curls).blob(12, 9, |d| c + d * v3(0.100, 0.118, 0.110) * if d.z > 0.45 && d.y < 0.35 { 0.62 } else { 1.0 });
    for k in 0..46 {
        let y = 1.0 - 1.62 * (k as f32 + 0.5) / 46.0;
        let a = k as f32 * 2.399_963;
        let ring = (1.0 - y * y).sqrt();
        let d = v3(a.sin() * ring, y, a.cos() * ring);
        if d.z > 0.42 && d.y < 0.36 {
            continue;
        }
        let r = 0.036 + 0.014 * hash(k, 33);
        s.ball(6, 4, c + d * v3(0.120, 0.128, 0.126), Vec3::splat(r), Quat::from_rotation_y(a));
    }
    belongings(&mut s);
    s.finish(true)
}

fn office_worker() -> (MeshAsset, CharacterRig) {
    let suit = mat("suit", 0.27, 1);
    let trouser = mat("trousers", 0.23, 2);
    let shirt = mat("shirt", 0.82, 3);
    let tie = mat("tie", 0.11, 4);
    let shoe = mat("shoes", 0.07, 5);
    let skin = mat("skin", 0.62, 6);
    const H: f32 = 0.985;

    let mut s = Sculptor::new("office_worker", human_pivots(H, 0.180, 0.090));
    street_legs(&mut s, H, trouser, shoe, 0.078, 0.048);
    hips(&mut s, trouser, H, 0.156);
    trunk(&mut s, shirt, H, [0.162, 0.160, 0.170, 0.180], 0.76);
    arms(&mut s, suit, suit, 0.058, 0.045, 1.02);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.96);
    }
    jacket(&mut s, suit, H, 0.186, 0.80, 0.900, 0.16);
    // Lapels frame shirt and tie.
    let chest = |x: f32, y: f32, out: f32| {
        let k = ((y - 1.33) / 0.13).clamp(0.0, 1.0);
        v3(x, y * H, 0.150 - 0.060 * k * k * (3.0 - 2.0 * k) - 0.9 * x * x + out)
    };
    s.on(b::TORSO, shirt).grid(4, 4, false, Side::Cloth(0.006), |u, v| chest((u - 0.5) * 0.150 * (1.0 - v), 1.472 - 0.260 * v, 0.004));
    s.on(b::TORSO, tie).grid(2, 5, false, Side::Cloth(0.007), |u, v| {
        chest((u - 0.5) * (0.026 + 0.022 * v), 1.462 - 0.300 * v, 0.012)
    });
    for e in [-1.0_f32, 1.0] {
        s.on(b::TORSO, suit).grid(2, 5, false, Side::Cloth(0.009), |u, v| {
            chest(e * (0.076 * (1.0 - v) + u * 0.056 * (1.0 - 0.75 * v)), 1.474 - 0.270 * v, 0.012 + 0.007 * u)
        });
    }
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 8), shade: [0.018, 0.0075], gaunt: 0.7, width: 0.98 }, H);
    brows(&mut s, mat("brow", 0.12, 9), H, 0.005);
    glasses(&mut s, H, "opt_glasses", 0.023);
    scarf(&mut s, H);
    top(&mut s, H, 0, Top::Crop, 0.14);
    top(&mut s, H, 1, Top::Balding, 0.30);
    top(&mut s, H, 2, Top::Messy, 0.22);
    top(&mut s, H, 3, Top::FlatCap, 0.36);
    belongings(&mut s);
    s.finish(true)
}

fn student_girl() -> (MeshAsset, CharacterRig) {
    let jumper = mat("jumper", 0.54, 1);
    let skirt_m = mat("skirt", 0.22, 2);
    let tights = mat("tights", 0.12, 3);
    let boot = mat("boots", 0.09, 4);
    let skin = mat("skin", 0.66, 5);
    let gear = mat("headphones", 0.16, 6);
    let pack = mat("pack", 0.33, 7);
    const H: f32 = 0.935;

    let mut s = Sculptor::new("student_girl", human_pivots(H, 0.152, 0.076));
    street_legs(&mut s, H, tights, boot, 0.060, 0.042);
    hips(&mut s, skirt_m, H, 0.142);
    // Jumper two sizes too big.
    trunk(&mut s, jumper, H, [0.166, 0.164, 0.166, 0.160], 0.80);
    arms(&mut s, jumper, jumper, 0.056, 0.048, 1.20);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.86);
    }
    ruff(&mut s, b::TORSO, jumper, v3(0.0, 1.462 * H, -0.004), [0.074, 0.070], 0.020, 0.0);
    let skirt = Skirt { top: 1.0 * H, hem: 0.56, waist: [0.150, 0.120], flare: [0.222, 0.200], tatter: 0.0, folds: 14.0, seed: 6 };
    skirt.panels(&mut s, skirt_m, -0.10);
    let soft = |d: Vec3, c: Vec3, r: Vec3| c + d.lerp(d / d.abs().max_element().max(1e-3), 0.55) * r;
    s.on(b::TORSO, pack).blob(12, 7, |d| soft(d, v3(0.0, 1.185 * H, -0.190), v3(0.098, 0.128, 0.052)));
    for e in [-1.0_f32, 1.0] {
        s.limb(5, 6, &[
            [0.078 * e, 1.320 * H, -0.134, 0.014, 0.005],
            [0.082 * e, 1.446 * H, -0.066, 0.014, 0.005],
            [0.086 * e, 1.444 * H, 0.024, 0.014, 0.005],
            [0.104 * e, 1.300 * H, 0.132, 0.014, 0.005],
            [0.150 * e, 1.120 * H, 0.080, 0.011, 0.005],
            [0.140 * e, 1.100 * H, -0.090, 0.011, 0.005],
        ]);
    }
    // Headphones around the neck.
    for e in [-1.0_f32, 1.0] {
        s.on(b::NECK, gear).ball(8, 4, v3(0.082 * e, 1.492 * H, 0.052), v3(0.018, 0.036, 0.036), Quat::from_rotation_y(0.5 * e));
    }
    s.on(b::NECK, gear).limb(5, 8, &[
        [0.090, 1.500 * H, 0.040, 0.007, 0.010],
        [0.078, 1.500 * H, -0.050, 0.007, 0.010],
        [0.0, 1.506 * H, -0.094, 0.010, 0.007],
        [-0.078, 1.500 * H, -0.050, 0.007, 0.010],
        [-0.090, 1.500 * H, 0.040, 0.007, 0.010],
    ]);
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 8), shade: [0.019, 0.008], gaunt: 0.2, width: 0.94 }, H);
    brows(&mut s, mat("brow", 0.14, 9), H, 0.0035);
    glasses(&mut s, H, "opt_glasses", 0.026);
    top(&mut s, H, 0, Top::Bob, 0.10);
    top(&mut s, H, 1, Top::Long, 0.30);
    top(&mut s, H, 2, Top::Beanie, 0.20);
    top(&mut s, H, 3, Top::Ponytail, 0.34);
    belongings(&mut s);
    s.finish(true)
}

fn builder() -> (MeshAsset, CharacterRig) {
    let shirt = mat("shirt", 0.36, 1);
    let vest = mat("vest", 0.62, 2);
    let strip = mat("reflective", 0.92, 3);
    let trouser = mat("work_trousers", 0.24, 4);
    let boot = mat("boots", 0.15, 5);
    let skin = mat("skin", 0.52, 6);
    let hat = mat("hard_hat", 0.80, 7);
    let leather = mat("tool_belt", 0.13, 8);
    const H: f32 = 0.985;

    let mut s = Sculptor::new("builder", human_pivots(H, 0.212, 0.104));
    street_legs(&mut s, H, trouser, boot, 0.096, 0.062);
    hips(&mut s, trouser, H, 0.182);
    // A belly that has met many lunches.
    trunk(&mut s, shirt, H, [0.194, 0.206, 0.210, 0.212], 0.84);
    arms(&mut s, shirt, skin, 0.072, 0.050, 0.95);
    for i in 0..2 {
        mitt(&mut s, i, skin, 1.12);
        let e = s.p[b::FOREARM[i]];
        s.on(b::UPPER_ARM[i], shirt).ball(8, 4, e + v3(0.0, 0.040, 0.004), v3(0.072, 0.026, 0.074), Quat::IDENTITY);
    }
    let shell = |a: f32, y: f32, out: f32| {
        let k = ((y - 1.32) / 0.12).clamp(0.0, 1.0);
        let r = 0.226 - 0.066 * k * k + out;
        v3(a.sin() * r, y * H, a.cos() * r * 0.84 + 0.002)
    };
    s.on(b::TORSO, vest).grid(18, 6, false, Side::Cloth(0.012), |u, v| {
        let a = 0.30 + (TAU - 0.60) * u;
        shell(a, 0.960 + (0.460 - 0.130 * a.sin().abs().powi(3)) * v, 0.0)
    });
    for y in [1.060_f32, 1.175] {
        s.on(b::TORSO, strip).grid(18, 1, false, Side::Cloth(0.003), |u, v| shell(0.32 + (TAU - 0.64) * u, y + 0.036 * v, 0.010));
    }
    for sd in [-1.0_f32, 1.0] {
        for back in [false, true] {
            s.on(b::TORSO, strip).grid(1, 3, false, Side::Cloth(0.003), |u, v| {
                let a = sd * (0.50 + 0.16 * u);
                shell(if back { PI - a } else { a }, 1.205 + 0.170 * v, 0.010)
            });
        }
    }
    s.on(b::TORSO, leather).band(16, 0.052, |a| v3(a.sin() * 0.202, 0.955, a.cos() * 0.170));
    s.cuboid(v3(-0.205, 0.890, 0.060), v3(0.030, 0.068, 0.058), Quat::from_rotation_y(-0.3));
    s.cuboid(v3(0.200, 0.900, 0.070), v3(0.028, 0.056, 0.050), Quat::from_rotation_y(0.3));
    s.rod(v3(0.232, 0.960, 0.010), v3(0.242, 0.660, -0.010), 0.013, 0.011);
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 9), shade: [0.018, 0.0072], gaunt: 0.1, width: 1.08 }, H);
    brows(&mut s, mat("brow", 0.15, 10), H, 0.0065);
    // Some have a beard, some only the moustache.
    beard(&mut s, mat("opt_beard", 0.18, 47), H, 0.020);
    s.on(b::HEAD, mat("brow", 0.15, 10));
    let c = v3(0.0, 1.645 * H, 0.016);
    for e in [-1.0_f32, 1.0] {
        s.ball(7, 3, c + v3(0.020 * e, -0.046, 0.108), v3(0.028, 0.010, 0.012), Quat::from_rotation_z(-0.28 * e));
    }
    s.on(b::HEAD, mat("hair", 0.18, 11)).blob(12, 8, |d| c + d * v3(0.092, 0.110, 0.110) * if d.z < 0.25 && d.y > -0.35 { 1.0 } else { 0.78 });
    // Hard hat with a ridge and a short peak.
    s.on(b::HEAD, hat).grid(18, 6, true, Side::Cloth(0.008), |u, v| {
        let a = u * TAU;
        let e = v * PI * 0.5;
        let ridge = 1.0 + 0.045 * (-(a.sin() * 7.0).powi(2)).exp() * v;
        c + v3(a.sin() * 0.114 * e.cos(), 0.056 + 0.100 * e.sin() * ridge, a.cos() * 0.132 * e.cos())
    });
    s.grid(18, 1, true, Side::Cloth(0.006), |u, v| {
        let a = u * TAU;
        let brim = 0.014 + 0.036 * a.cos().max(0.0).powi(2);
        c + v3(a.sin() * (0.113 + brim * v), 0.058 - 0.008 * v, a.cos() * (0.131 + brim * v))
    });
    belongings(&mut s);
    s.finish(true)
}

fn mother() -> (MeshAsset, CharacterRig) {
    let coat = mat("coat", 0.46, 1);
    let trim = mat("collar", 0.24, 2);
    let trouser = mat("trousers", 0.17, 3);
    let boot = mat("boots", 0.10, 4);
    let skin = mat("skin", 0.62, 5);
    let purse = mat("purse", 0.12, 6);
    const H: f32 = 0.955;

    let mut s = Sculptor::new("mother", human_pivots(H, 0.162, 0.084));
    street_legs(&mut s, H, trouser, boot, 0.070, 0.046);
    hips(&mut s, trouser, H, 0.156);
    trunk(&mut s, coat, H, [0.166, 0.144, 0.164, 0.166], 0.80);
    arms(&mut s, coat, coat, 0.055, 0.044, 1.15);
    for i in 0..2 {
        mitt(&mut s, i, skin, 0.90);
    }
    let skirt = Skirt { top: 1.03 * H, hem: 0.44, waist: [0.154, 0.124], flare: [0.246, 0.222], tatter: 0.0, folds: 6.0, seed: 14 };
    skirt.panels(&mut s, coat, 0.03);
    s.on(b::TORSO, trim).band(16, 0.040, |a| v3(a.sin() * 0.156, 1.050 * H, a.cos() * 0.126));
    s.cuboid(v3(0.0, 1.050 * H, 0.128), v3(0.024, 0.026, 0.005), Quat::IDENTITY);
    for e in [-1.0_f32, 1.0] {
        // Wide collar, two rows of buttons.
        s.on(b::TORSO, trim).grid(3, 4, false, Side::Cloth(0.010), |u, v| {
            let y = 1.478 - 0.150 * v;
            let k = ((y - 1.33) / 0.13).clamp(0.0, 1.0);
            v3(e * (0.050 * (1.0 - v) + 0.070 * u * (1.0 - 0.7 * v)), y * H, 0.142 - 0.058 * k + 0.008 * u)
        });
        for y in [1.250_f32, 1.150] {
            s.ball(6, 3, v3(0.046 * e, y * H, 0.134), v3(0.011, 0.011, 0.006), Quat::IDENTITY);
        }
    }
    strap(&mut s, purse, 1.0, H, [0.178, 0.142], 0.170);
    s.on(b::TORSO, purse).blob(10, 6, |d| {
        v3(-0.196, 0.880, 0.030) + d.lerp(d / d.abs().max_element().max(1e-3), 0.5) * v3(0.030, 0.062, 0.088)
    });
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 8), shade: [0.019, 0.008], gaunt: 0.4, width: 0.95 }, H);
    brows(&mut s, mat("brow", 0.12, 9), H, 0.0035);
    scarf(&mut s, H);
    top(&mut s, H, 0, Top::Long, 0.18);
    top(&mut s, H, 1, Top::Bun, 0.32);
    top(&mut s, H, 2, Top::Bob, 0.24);
    top(&mut s, H, 3, Top::Beanie, 0.14);
    belongings(&mut s);
    s.finish(true)
}

/// About six years old: 1.15 m, a big head, a puffy jacket and a bobble hat.
fn child() -> (MeshAsset, CharacterRig) {
    let puffer = mat("puffer", 0.56, 1);
    let trouser = mat("trousers", 0.25, 2);
    let boot = mat("boots", 0.62, 3);
    let skin = mat("skin", 0.68, 4);
    let wool = mat("wool", 0.30, 5);
    let bobble = mat("bobble", 0.80, 6);
    let pack = mat("pack", 0.20, 7);
    const H: f32 = 0.80;

    let mut s = Sculptor::new("child", human_pivots(H, 0.150, 0.076));
    street_legs(&mut s, H, trouser, boot, 0.074, 0.054);
    hips(&mut s, trouser, H, 0.140);
    trunk(&mut s, puffer, H, [0.164, 0.170, 0.172, 0.158], 0.84);
    arms(&mut s, puffer, puffer, 0.060, 0.052, 1.0);
    for i in 0..2 {
        // Mittens.
        mitt(&mut s, i, wool, 0.98);
    }
    // Quilted rings of the jacket.
    for (k, y) in [0.985_f32, 1.075, 1.165, 1.255, 1.340].into_iter().enumerate() {
        let r = [0.158, 0.168, 0.170, 0.168, 0.148][k];
        s.on(b::TORSO, puffer).grid(14, 4, true, Side::Out, |u, v| {
            let (a, t) = (u * TAU, v * TAU);
            let q = r + 0.028 * t.cos();
            v3(a.sin() * q, y * H + 0.036 * t.sin(), a.cos() * q * 0.86)
        });
    }
    ruff(&mut s, b::NECK, wool, v3(0.0, 1.450 * H, 0.0), [0.082, 0.080], 0.032, 0.06);
    s.on(b::TORSO, pack).blob(10, 7, |d| v3(0.0, 1.17 * H, -0.210) + d.lerp(d / d.abs().max_element().max(1e-3), 0.5) * v3(0.092, 0.106, 0.050));
    head(&mut s, Face { skin, dark: mat("shade", 0.07, 8), shade: [0.021, 0.0095], gaunt: 0.0, width: 1.06 }, H);
    brows(&mut s, mat("brow", 0.16, 9), H, 0.0035);
    let c = v3(0.0, 1.645 * H, 0.016);
    for x in [-0.040_f32, 0.0, 0.040] {
        let o = c + v3(x, 0.070, 0.092);
        s.on(b::HEAD, mat("hair", 0.24, 10)).spike(o, o + v3(0.006, -0.010, 0.020), o + v3(0.016, -0.038, 0.014), 0.020);
    }
    s.on(b::HEAD, wool).grid(16, 6, true, Side::Cloth(0.012), |u, v| {
        let a = u * TAU;
        let [r, y] = [[0.110_f32, 0.010], [0.114, 0.056], [0.108, 0.066], [0.100, 0.100], [0.070, 0.136], [0.030, 0.150], [0.002, 0.152]]
            [(v * 6.0).round() as usize];
        // Pulled down over the ears.
        let flap = if v < 0.1 { -0.046 * a.sin().abs().powi(3) } else { 0.0 };
        c + v3(a.sin() * r, y + 0.020 * a.cos() + flap, a.cos() * r * 1.10)
    });
    s.on(b::HEAD, bobble).ball(8, 6, c + v3(0.0, 0.176, 0.0), v3(0.038, 0.036, 0.038), Quat::IDENTITY);
    cup(&mut s);
    s.resize(0.80);
    s.finish(true)
}

/// The regular who has jogged past the café every day for thirty years.
fn jogger_old() -> (MeshAsset, CharacterRig) {
    let tracksuit = mat("tracksuit", 0.40, 1);
    let stripe = mat("stripes", 0.88, 2);
    let shorts = mat("shorts", 0.20, 3);
    let skin = mat("skin", 0.60, 4);
    let sock = mat("socks", 0.84, 5);
    let shoe = mat("trainers", 0.34, 6);
    let white = mat("white_hair", 0.84, 7);
    let band = mat("headband", 0.22, 8);
    const H: f32 = 0.965;

    let mut s = Sculptor::new("jogger_old", human_pivots(H, 0.166, 0.086));
    // Thin bare legs, knee socks and very short shorts.
    street_legs(&mut s, H, skin, shoe, 0.058, 0.036);
    for (i, _) in SIDES {
        let (hip, knee, ankle) = (s.p[b::THIGH[i]], s.p[b::SHIN[i]], s.p[b::FOOT[i]]);
        s.on(b::THIGH[i], shorts).limb(8, 2, &[
            [hip.x, hip.y + 0.02, 0.0, 0.086, 0.092],
            [hip.x, 0.80 * H, 0.008, 0.086, 0.092],
            [hip.x, 0.745 * H, 0.010, 0.088, 0.094],
        ]);
        s.on(b::SHIN[i], sock).limb(8, 4, &[
            [knee.x, 0.420 * H, 0.008, 0.050, 0.054],
            [knee.x, 0.330 * H, -0.002, 0.050, 0.054],
            [ankle.x, 0.150, -0.014, 0.046, 0.050],
        ]);
    }
    hips(&mut s, shorts, H, 0.148);
    trunk(&mut s, tracksuit, H, [0.158, 0.160, 0.162, 0.166], 0.82);
    arms(&mut s, tracksuit, tracksuit, 0.054, 0.042, 1.05);
    for (i, sd) in SIDES {
        mitt(&mut s, i, skin, 0.94);
        // Two stripes down each sleeve.
        let (sh, el, wr) = (s.p[b::UPPER_ARM[i]], s.p[b::FOREARM[i]], s.p[b::HAND[i]]);
        for z in [-0.014_f32, 0.014] {
            let o = v3(sd * 0.052, 0.0, z);
            s.on(b::UPPER_ARM[i], stripe).rod(sh.lerp(el, 0.10) + o, sh.lerp(el, 0.96) + o * 0.9, 0.006, 0.006);
            s.on(b::FOREARM[i], stripe).rod(el.lerp(wr, 0.06) + o * 0.9, el.lerp(wr, 0.86) + o * 0.85, 0.006, 0.006);
        }
    }
    s.on(b::TORSO, stripe).rod(v3(0.0, 1.440 * H, 0.082), v3(0.0, 1.000 * H, 0.134), 0.006, 0.006);
    ruff(&mut s, b::TORSO, tracksuit, v3(0.0, 1.462 * H, -0.006), [0.074, 0.070], 0.022, 0.0);
    // Stopwatch on a string.
    s.on(b::TORSO, band).ball(8, 4, v3(0.0, 1.240 * H, 0.150), v3(0.022, 0.022, 0.009), Quat::IDENTITY);
    for e in [-1.0_f32, 1.0] {
        s.rod(v3(0.056 * e, 1.440 * H, 0.074), v3(0.004 * e, 1.262 * H, 0.150), 0.003, 0.003);
    }
    head(&mut s, Face { skin, dark: mat("shade", 0.06, 9), shade: [0.019, 0.008], gaunt: 1.3, width: 0.95 }, H);
    brows(&mut s, white, H, 0.007);
    let c = v3(0.0, 1.645 * H, 0.016);
    for e in [-1.0_f32, 1.0] {
        // Handlebar moustache.
        s.on(b::HEAD, white).ball(7, 3, c + v3(0.022 * e, -0.046, 0.108), v3(0.028, 0.011, 0.013), Quat::from_rotation_z(-0.20 * e));
        let o = c + v3(0.046 * e, -0.050, 0.100);
        s.spike(o, o + v3(0.018 * e, -0.004, 0.0), o + v3(0.030 * e, 0.022, -0.004), 0.009);
    }
    s.on(b::HEAD, white).blob(14, 9, |d| {
        let grows = d.z < 0.30 && (-0.60..0.62).contains(&d.y);
        c + d * v3(0.092, 0.120, 0.112) * if grows { 1.05 + 0.07 * (d.x * 19.0 + d.y * 23.0).sin() } else { 0.76 }
    });
    s.on(b::HEAD, band).grid(16, 2, true, Side::Cloth(0.005), |u, v| {
        let a = u * TAU;
        c + v3(a.sin() * 0.093, 0.058 + 0.030 * v + 0.010 * a.cos(), a.cos() * 0.110)
    });
    belongings(&mut s);
    s.finish(true)
}
