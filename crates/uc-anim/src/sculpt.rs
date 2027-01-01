//! Smooth-shaded procedural modelling helpers for characters.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use uc_core::{Quat, Vec3};

use crate::rig::{CharacterRig, bone};
use crate::{MeshAsset, MeshVertex, Submesh};

/// Ink & Ember surface: near-monochrome colour, ember glow and outline id.
#[derive(Clone, Copy)]
pub(crate) struct Mat {
    pub name: &'static str,
    pub color: [f32; 3],
    pub ember: f32,
    /// Surfaces that share an id are not separated by a material ink line.
    pub id: u32,
}

pub(crate) const fn mat(name: &'static str, grey: f32, id: u32) -> Mat {
    Mat {
        name,
        color: [grey, grey * 0.985, grey * 0.96],
        ember: 0.0,
        id,
    }
}

pub(crate) const fn ember(name: &'static str, glow: f32, id: u32) -> Mat {
    Mat {
        name,
        color: [1.0, 0.35, 0.06],
        ember: glow,
        id,
    }
}

#[derive(Default)]
struct Geo {
    verts: Vec<MeshVertex>,
    indices: Vec<u32>,
}

/// Which way a surface patch faces.
#[derive(Clone, Copy)]
pub(crate) enum Side {
    /// Away from the axis of each ring.
    Out,
    /// Visible from both sides, this thick in the middle.
    Cloth(f32),
}

/// Collects geometry per (bone, material) and turns it into a mesh plus its rig.
pub(crate) struct Sculptor {
    name: &'static str,
    pub p: [Vec3; bone::COUNT],
    parts: BTreeMap<(usize, u32, &'static str), (Mat, Geo)>,
    current: (usize, Mat),
    /// Radial wrinkle depth applied to [`Sculptor::limb`].
    pub rough: f32,
}

/// Smooth repeatable noise in about [-1, 1] on a ring (angle `a`) by height `v`.
pub(crate) fn wrinkle(a: f32, v: f32, seed: f32) -> f32 {
    0.45 * (3.0 * a + 9.0 * v + seed * 1.7).sin()
        + 0.33 * (5.0 * a - 14.0 * v + seed * 2.9).sin()
        + 0.22 * (2.0 * a + 23.0 * v - seed * 4.1).sin()
}

/// Repeatable hash in [0, 1).
pub(crate) fn hash(i: i32, seed: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 13;
    h = h.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65536.0
}

pub(crate) fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// `[x, y, z, half_width, half_depth]` stations smoothly joined by Catmull-Rom.
pub(crate) type Station = [f32; 5];

fn sample(st: &[Station], t: f32) -> Station {
    let n = st.len() - 1;
    let f = t.clamp(0.0, 1.0) * n as f32;
    let i = (f.floor() as usize).min(n - 1);
    let u = f - i as f32;
    let get = |k: isize| st[k.clamp(0, n as isize) as usize];
    let (a, b, c, d) = (
        get(i as isize - 1),
        get(i as isize),
        get(i as isize + 1),
        get(i as isize + 2),
    );
    let mut out = [0.0; 5];
    for k in 0..5 {
        out[k] = 0.5
            * (2.0 * b[k]
                + (c[k] - a[k]) * u
                + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * u * u
                + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * u * u * u);
    }
    out[3] = out[3].max(0.0005);
    out[4] = out[4].max(0.0005);
    out
}

impl Sculptor {
    pub fn new(name: &'static str, pivots: [Vec3; bone::COUNT]) -> Self {
        Self {
            name,
            p: pivots,
            parts: BTreeMap::new(),
            current: (0, mat("none", 0.2, 0)),
            rough: 0.0,
        }
    }

    /// Selects the bone and surface that following shapes belong to.
    pub fn on(&mut self, bone: usize, m: Mat) -> &mut Self {
        self.current = (bone, m);
        self
    }

    fn geo(&mut self) -> &mut Geo {
        let (b, m) = self.current;
        &mut self
            .parts
            .entry((b, m.id, m.name))
            .or_insert_with(|| (m, Geo::default()))
            .1
    }

    /// Surface sampled from `f(u, v)` with `u, v` in [0, 1]; `wrap` joins `u = 1` to `u = 0`.
    pub fn grid(&mut self, nu: usize, nv: usize, wrap: bool, side: Side, f: impl Fn(f32, f32) -> Vec3) {
        let cols = if wrap { nu } else { nu + 1 };
        let mut pos = Vec::with_capacity(cols * (nv + 1));
        for j in 0..=nv {
            for i in 0..cols {
                pos.push(f(i as f32 / nu as f32, j as f32 / nv as f32));
            }
        }
        let at = |i: usize, j: usize| j * cols + i % cols;
        let mut normals = vec![Vec3::ZERO; pos.len()];
        let mut tris = Vec::with_capacity(nu * nv * 2);
        for j in 0..nv {
            for i in 0..nu {
                let next = if wrap { (i + 1) % cols } else { i + 1 };
                let (a, b, c, d) = (at(i, j), at(next, j), at(next, j + 1), at(i, j + 1));
                for t in [[a, b, c], [a, c, d]] {
                    let n = (pos[t[1]] - pos[t[0]]).cross(pos[t[2]] - pos[t[0]]);
                    if n.length() > 1e-9 {
                        for k in t {
                            normals[k] += n;
                        }
                        tris.push(t);
                    }
                }
            }
        }
        // Weld the normals of rings that collapse to a point.
        let mut centers = Vec::with_capacity(nv + 1);
        for j in 0..=nv {
            let row = j * cols..(j + 1) * cols;
            let c = pos[row.clone()].iter().copied().sum::<Vec3>() / cols as f32;
            if pos[row.clone()].iter().all(|p| (*p - c).length() < 1e-4) {
                let n = normals[row.clone()].iter().copied().sum::<Vec3>();
                normals[row].fill(n);
            }
            centers.push(c);
        }
        let middle = centers.iter().copied().sum::<Vec3>() / centers.len() as f32;
        let mut outward = 0.0;
        for (k, n) in normals.iter().enumerate() {
            outward += n.dot(pos[k] - centers[k / cols]) + n.dot(pos[k] - middle) * 0.25;
        }
        let flip = matches!(side, Side::Out) && outward < 0.0;
        for (k, n) in normals.iter_mut().enumerate() {
            *n = n.normalize_or_zero();
            if n.length_squared() < 0.5 {
                *n = (pos[k] - middle).normalize_or(Vec3::Y) * if flip { -1.0 } else { 1.0 };
            }
        }
        let layers: &[(f32, bool)] = match side {
            Side::Out => &[(0.0, false)],
            Side::Cloth(_) => &[(0.5, false), (-0.5, true)],
        };
        let geo = self.geo();
        for &(offset, back) in layers {
            let base = geo.verts.len() as u32;
            let invert = flip != back;
            for (k, p) in pos.iter().enumerate() {
                let (i, j) = (k % cols, k / cols);
                let edge = j == 0 || j == nv || (!wrap && (i == 0 || i == cols - 1));
                let thick = match side {
                    Side::Cloth(t) if !edge => t * offset,
                    _ => 0.0,
                };
                let n = if invert { -normals[k] } else { normals[k] };
                geo.verts.push(MeshVertex {
                    position: (*p + normals[k] * thick).to_array(),
                    normal: n.to_array(),
                });
            }
            for t in &tris {
                let t = if invert { [t[0], t[2], t[1]] } else { *t };
                geo.indices.extend(t.map(|k| base + k as u32));
            }
        }
    }

    /// Rounded limb or body through elliptical stations, with domed ends.
    pub fn limb(&mut self, sides: usize, segs: usize, st: &[Station]) {
        let rough = self.rough;
        let seed = self.parts.len() as f32 + st[0][0] * 7.0;
        const CAP: usize = 2;
        let rows = segs + 2 * CAP;
        let center = |t: f32| {
            let s = sample(st, t);
            v3(s[0], s[1], s[2])
        };
        self.grid(sides, rows, true, Side::Out, |u, v| {
            let row = (v * rows as f32).round();
            let t = ((row - CAP as f32) / segs as f32).clamp(0.0, 1.0);
            let s = sample(st, t);
            let c = v3(s[0], s[1], s[2]);
            let e = 0.5 / segs as f32;
            let dir = (center((t + e).min(1.0)) - center((t - e).max(0.0))).normalize_or(Vec3::Y);
            let x = (Vec3::X - dir * dir.x).normalize_or(Vec3::Z);
            let z = x.cross(dir);
            // Quarter-circle domes beyond both ends.
            let over = if row < CAP as f32 {
                -(1.0 - row / CAP as f32)
            } else {
                ((row - (segs + CAP) as f32) / CAP as f32).max(0.0)
            };
            let shrink = (over.abs() * PI * 0.5).cos();
            let push = (over * PI * 0.5).sin() * s[3].min(s[4]) * 0.8;
            let a = u * TAU;
            let k = shrink * (1.0 + rough * wrinkle(a, t, seed) * (1.0 - over.abs()));
            c + dir * push + x * (a.cos() * s[3] * k) + z * (a.sin() * s[4] * k)
        });
    }

    /// Thin round rod.
    pub fn rod(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32) {
        self.limb(5, 1, &[[a.x, a.y, a.z, ra, ra], [b.x, b.y, b.z, rb, rb]]);
    }

    /// Spike or claw that bends through `mid`.
    pub fn spike(&mut self, base: Vec3, mid: Vec3, tip: Vec3, r: f32) {
        self.grid(5, 3, true, Side::Out, |u, v| {
            let p = base.lerp(mid, v).lerp(mid.lerp(tip, v), v);
            let dir = (mid - base).lerp(tip - mid, v).normalize_or(Vec3::Y);
            let x = dir.any_orthonormal_vector();
            let z = x.cross(dir);
            let a = u * TAU;
            p + (x * a.cos() + z * a.sin()) * (r * (1.0 - v))
        });
    }

    pub fn ball(&mut self, sides: usize, rows: usize, c: Vec3, r: Vec3, rot: Quat) {
        self.blob(sides, rows, |d| c + rot * (d * r));
    }

    /// Closed surface from a mapping of the unit sphere.
    pub fn blob(&mut self, sides: usize, rows: usize, f: impl Fn(Vec3) -> Vec3) {
        self.grid(sides, rows, true, Side::Out, |u, v| {
            let (a, b) = (u * TAU, v * PI);
            f(v3(a.sin() * b.sin(), b.cos(), a.cos() * b.sin()))
        });
    }

    /// Flat strip around the body, `f(angle)` giving its centre line.
    pub fn band(&mut self, sides: usize, width: f32, f: impl Fn(f32) -> Vec3) {
        self.grid(sides, 1, true, Side::Out, |u, v| {
            f(u * TAU) + Vec3::Y * ((v - 0.5) * width)
        });
    }

    /// Hard-edged box.
    pub fn cuboid(&mut self, c: Vec3, half: Vec3, rot: Quat) {
        let geo = self.geo();
        for axis in 0..3 {
            for sign in [-1.0_f32, 1.0] {
                let mut n = Vec3::ZERO;
                n[axis] = sign;
                let (t, b) = (n.yzx(), n.yzx().cross(n));
                let base = geo.verts.len() as u32;
                for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    geo.verts.push(MeshVertex {
                        position: (c + rot * ((n + t * i + b * j) * half)).to_array(),
                        normal: (rot * n).to_array(),
                    });
                }
                // t x b = -n * sign cancels out, so test the winding directly.
                let quad = if t.cross(b).dot(n) > 0.0 {
                    [0, 1, 2, 0, 2, 3]
                } else {
                    [0, 2, 1, 0, 3, 2]
                };
                geo.indices.extend(quad.map(|k| base + k));
            }
        }
    }

    /// Shrinks everything built so far, joints included.
    pub fn resize(&mut self, k: f32) {
        for p in &mut self.p {
            *p *= k;
        }
        for (_, geo) in self.parts.values_mut() {
            for v in &mut geo.verts {
                v.position = v.position.map(|x| x * k);
            }
        }
    }

    /// Builds the mesh (turned to look along `-Z` when `turned`) and its rig.
    pub fn finish(self, turned: bool) -> (MeshAsset, CharacterRig) {
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let mut submeshes = Vec::new();
        let mut bones = Vec::new();
        let mut names = Vec::new();
        for ((b, _, _), (m, geo)) in self.parts {
            let base = verts.len() as u32;
            submeshes.push(Submesh {
                name: format!("b{b:02}_{}", m.name),
                index_start: indices.len() as u32,
                index_count: geo.indices.len() as u32,
                base_color: m.color,
                ember_intensity: m.ember,
                material_id_offset: m.id,
            });
            bones.push(b);
            names.push(m.name);
            indices.extend(geo.indices.iter().map(|i| i + base));
            verts.extend(geo.verts.into_iter().map(|mut v| {
                // Whatever is modelled into the ground is cut off flat.
                v.position[1] = v.position[1].max(0.0);
                if turned {
                    for c in [&mut v.position, &mut v.normal] {
                        c[0] = -c[0];
                        c[2] = -c[2];
                    }
                }
                v
            }));
        }
        let mesh = MeshAsset::from_parts(self.name, verts, indices, submeshes);
        let rig = CharacterRig::new(self.p, bones, names, turned, &mesh);
        (mesh, rig)
    }
}

/// Swizzle used by [`Sculptor::cuboid`].
trait Yzx {
    fn yzx(self) -> Vec3;
}

impl Yzx for Vec3 {
    fn yzx(self) -> Vec3 {
        v3(self.y, self.z, self.x)
    }
}
