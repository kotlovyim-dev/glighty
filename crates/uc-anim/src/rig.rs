//! Rigid-part character rigs shared by the mesh builders and the procedural animator.
//!
//! Every character uses the same bone list, so one animator drives all of them. Bones that a
//! character does not need simply have no submesh and cost nothing to draw.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use uc_core::Vec3;

use crate::MeshAsset;

/// Bone indices. Left is the character's own left.
pub mod bone {
    pub const PELVIS: usize = 0;
    pub const TORSO: usize = 1;
    pub const NECK: usize = 2;
    pub const HEAD: usize = 3;
    pub const UPPER_ARM: [usize; 2] = [4, 5];
    pub const FOREARM: [usize; 2] = [6, 7];
    pub const HAND: [usize; 2] = [8, 9];
    pub const THIGH: [usize; 2] = [10, 11];
    pub const SHIN: [usize; 2] = [12, 13];
    pub const FOOT: [usize; 2] = [14, 15];
    pub const PANEL_FRONT: [usize; 2] = [16, 17];
    pub const PANEL_BACK: [usize; 2] = [18, 19];
    /// Loose cloth or quills hanging from the shoulders.
    pub const CAPE: usize = 20;
    /// Item held in (or planted beside) each hand.
    pub const PROP: [usize; 2] = [21, 22];
    /// Ember core inside a monster's chest.
    pub const CORE: usize = 23;
    /// Halves of the Stalker's split skull, or the Drone's jaw (index 0).
    pub const JAW: [usize; 2] = [24, 25];
    /// Things picked up for a while (cup, broom, phone), modelled around their own pivot.
    /// The animator puts them into the left, or the right, hand.
    pub const HELD: [usize; 2] = [26, 27];
    /// Moving parts of a face: irises, upper lids, brows, mouth.
    pub const EYES: usize = 28;
    pub const LIDS: usize = 29;
    pub const BROWS: usize = 30;
    pub const MOUTH: usize = 31;
    pub const COUNT: usize = 32;
}

/// Rest pose joints and the submesh-to-bone table of one character.
///
/// Pivots are in *rig space*: feet at `y = 0`, the character looks along `+Z`, and its left hand is
/// on `+X`. Meshes of characters whose simulation forward is `-Z` are stored turned by 180 degrees;
/// `turned` says so.
#[derive(Clone, Debug)]
pub struct CharacterRig {
    pub pivots: [Vec3; bone::COUNT],
    /// Bone of every submesh, in submesh order.
    pub submesh_bones: Vec<usize>,
    /// Material name of every submesh. Some prefixes have a meaning:
    /// `held_x` shows only while the character holds `x`, `opt_x` belongs to some people only,
    /// and of all `alt0_`, `alt1_`, ... each person has exactly one.
    pub submesh_names: Vec<&'static str>,
    pub turned: bool,
    /// Outermost rest-pose points of every bone in rig space, used to keep bodies above the floor.
    pub hull: Vec<Vec<Vec3>>,
}

impl CharacterRig {
    pub(crate) fn new(
        pivots: [Vec3; bone::COUNT],
        submesh_bones: Vec<usize>,
        submesh_names: Vec<&'static str>,
        turned: bool,
        mesh: &MeshAsset,
    ) -> Self {
        let mut hull = vec![Vec::new(); bone::COUNT];
        let dirs = support_directions();
        // Held things are anywhere and nowhere, so they never decide where the body rests.
        for (b, points) in hull.iter_mut().enumerate().filter(|(b, _)| !bone::HELD.contains(b)) {
            let mut best = vec![(f32::NEG_INFINITY, Vec3::ZERO); dirs.len()];
            for (sub, _) in mesh.submeshes.iter().zip(&submesh_bones).filter(|(_, sb)| **sb == b) {
                let range = sub.index_start as usize..(sub.index_start + sub.index_count) as usize;
                for &i in &mesh.indices[range] {
                    let mut p = Vec3::from_array(mesh.vertices[i as usize].position);
                    if turned {
                        p = Vec3::new(-p.x, p.y, -p.z);
                    }
                    for (slot, dir) in best.iter_mut().zip(&dirs) {
                        let d = p.dot(*dir);
                        if d > slot.0 {
                            *slot = (d, p);
                        }
                    }
                }
            }
            for (_, p) in best.iter().filter(|(d, _)| d.is_finite()) {
                if !points.contains(p) {
                    points.push(*p);
                }
            }
        }
        Self {
            pivots,
            submesh_bones,
            submesh_names,
            turned,
            hull,
        }
    }
}

fn support_directions() -> Vec<Vec3> {
    let mut dirs = Vec::new();
    for x in -2..=2 {
        for y in -2..=2 {
            for z in -2..=2 {
                if (x, y, z) != (0, 0, 0) {
                    dirs.push(Vec3::new(x as f32, y as f32, z as f32).normalize());
                }
            }
        }
    }
    dirs
}

/// Rig of a built-in character, or `None` for props and unknown names.
pub fn character_rig(name: &str) -> Option<&'static CharacterRig> {
    static RIGS: OnceLock<BTreeMap<String, CharacterRig>> = OnceLock::new();
    RIGS.get_or_init(|| {
        crate::characters::build_all()
            .into_iter()
            .map(|(mesh, rig)| (mesh.name, rig))
            .collect()
    })
    .get(name)
}
