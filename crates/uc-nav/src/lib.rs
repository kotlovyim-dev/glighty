//! Deterministic tiled navigation grid and incremental dirty-tile carving.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use serde::{Deserialize, Serialize};
use uc_core::Vec3;

/// Tile edge length in meters (`16 x 16` cells at `0.5` m per cell).
pub const TILE_SIZE: f32 = 8.0;
/// Cell edge length in meters.
pub const CELL_SIZE: f32 = 0.5;
/// Number of cells per tile edge.
pub const TILE_CELLS: usize = 16;

const ALL_PROFILES: [NavAgentProfile; 3] = [
    NavAgentProfile::Drone,
    NavAgentProfile::Human,
    NavAgentProfile::Stalker,
];
const MAX_PROFILE_RADIUS: f32 = 0.55;
const FLOOR_IGNORE_MAX_Y: f32 = 0.1;

/// Clearance profile for pathfinding and dynamic obstacle checks.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NavAgentProfile {
    Drone,
    Human,
    Stalker,
}

impl NavAgentProfile {
    pub fn radius(self) -> f32 {
        match self {
            Self::Drone => 0.35,
            Self::Human => 0.40,
            Self::Stalker => 0.55,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Drone => 0,
            Self::Human => 1,
            Self::Stalker => 2,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct ObstacleAabb {
    min: Vec3,
    max: Vec3,
    dynamic: bool,
}

/// Baked `16 x 16` occupancy bitmasks for all three [`NavAgentProfile`] values.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
struct NavTile {
    /// `blocked[profile_idx][local_z]` has bit `local_x` set when occupied.
    blocked: [[u16; TILE_CELLS]; 3],
}

impl NavTile {
    fn is_blocked(&self, local_x: usize, local_z: usize, profile: NavAgentProfile) -> bool {
        (self.blocked[profile.index()][local_z] & (1u16 << local_x)) != 0
    }

    fn set_blocked(&mut self, local_x: usize, local_z: usize, profile: NavAgentProfile) {
        self.blocked[profile.index()][local_z] |= 1u16 << local_x;
    }
}

/// Deterministic tiled XZ navigation grid supporting incremental dirty-tile carving.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct NavGrid {
    bounds_min: Vec3,
    bounds_max: Vec3,
    min_gx: i32,
    min_gz: i32,
    max_gx: i32,
    max_gz: i32,
    min_tx: i32,
    min_tz: i32,
    max_tx: i32,
    max_tz: i32,
    obstacles: BTreeMap<String, ObstacleAabb>,
    tiles: BTreeMap<(i32, i32), NavTile>,
    dirty_tiles: BTreeSet<(i32, i32)>,
}

impl NavGrid {
    /// Constructs a new empty navigation grid covering `[bounds_min, bounds_max]` in XZ.
    pub fn new(bounds_min: Vec3, bounds_max: Vec3) -> Self {
        let min = bounds_min.min(bounds_max);
        let max = bounds_min.max(bounds_max);

        let min_gx = (min.x / CELL_SIZE).floor() as i32;
        let min_gz = (min.z / CELL_SIZE).floor() as i32;
        let max_gx = ((max.x / CELL_SIZE).ceil() as i32 - 1).max(min_gx);
        let max_gz = ((max.z / CELL_SIZE).ceil() as i32 - 1).max(min_gz);

        let (min_tx, min_tz) = cell_to_tile(min_gx, min_gz);
        let (max_tx, max_tz) = cell_to_tile(max_gx, max_gz);

        Self {
            bounds_min: min,
            bounds_max: max,
            min_gx,
            min_gz,
            max_gx,
            max_gz,
            min_tx,
            min_tz,
            max_tx,
            max_tz,
            obstacles: BTreeMap::new(),
            tiles: BTreeMap::new(),
            dirty_tiles: BTreeSet::new(),
        }
    }

    /// Registers or replaces an obstacle AABB and marks overlapped tiles dirty.
    pub fn add_obstacle_aabb(&mut self, id: &str, min: Vec3, max: Vec3, dynamic: bool) {
        let norm_min = min.min(max);
        let norm_max = min.max(max);
        let obs = ObstacleAabb {
            min: norm_min,
            max: norm_max,
            dynamic,
        };

        if let Some(prev) = self.obstacles.insert(id.to_string(), obs.clone()) {
            self.mark_obstacle_dirty(&prev);
        }
        self.mark_obstacle_dirty(&obs);
    }

    /// Removes an obstacle by ID and marks its previously overlapped tiles dirty.
    pub fn remove_obstacle(&mut self, id: &str) -> bool {
        if let Some(prev) = self.obstacles.remove(id) {
            self.mark_obstacle_dirty(&prev);
            true
        } else {
            false
        }
    }

    /// Recomputes up to `max_tiles` dirty tiles in deterministic coordinate order.
    pub fn process_dirty_tiles(&mut self, max_tiles: usize) -> usize {
        let mut processed = 0;
        while processed < max_tiles {
            let Some(tile_coord) = self.dirty_tiles.pop_first() else {
                break;
            };
            let tile = self.rebuild_tile(tile_coord);
            self.tiles.insert(tile_coord, tile);
            processed += 1;
        }
        processed
    }

    /// Returns the number of tiles awaiting rebake.
    pub fn dirty_tile_count(&self) -> usize {
        self.dirty_tiles.len()
    }

    /// Returns `true` if `pos` is out of bounds or blocked for `profile`.
    pub fn is_blocked(&self, pos: Vec3, profile: NavAgentProfile) -> bool {
        if pos.x < self.bounds_min.x
            || pos.x > self.bounds_max.x
            || pos.z < self.bounds_min.z
            || pos.z > self.bounds_max.z
        {
            return true;
        }
        let (gx, gz) = self.clamped_cell(pos);
        self.is_cell_blocked(gx, gz, profile)
    }

    /// Deterministic 8-connected A* with octile heuristic and line-of-sight pruning.
    pub fn find_path(
        &self,
        start: Vec3,
        goal: Vec3,
        profile: NavAgentProfile,
    ) -> Option<Vec<Vec3>> {
        let start_cell = self.clamped_cell(start);
        let goal_cell = self.clamped_cell(goal);

        if self.is_cell_blocked(goal_cell.0, goal_cell.1, profile) {
            return None;
        }

        if start_cell == goal_cell {
            return Some(vec![cell_to_world(goal_cell.0, goal_cell.1, start.y)]);
        }

        let mut open: BinaryHeap<Reverse<(u32, u32, i32, i32)>> = BinaryHeap::new();
        let mut g_score: BTreeMap<(i32, i32), f32> = BTreeMap::new();
        let mut came_from: BTreeMap<(i32, i32), (i32, i32)> = BTreeMap::new();

        let h0 = octile_heuristic(start_cell, goal_cell);
        g_score.insert(start_cell, 0.0);
        open.push(Reverse((h0.to_bits(), 0.0_f32.to_bits(), start_cell.0, start_cell.1)));

        const DIRS: [(i32, i32, f32); 8] = [
            (1, 0, 1.0),
            (-1, 0, 1.0),
            (0, 1, 1.0),
            (0, -1, 1.0),
            (1, 1, std::f32::consts::SQRT_2),
            (1, -1, std::f32::consts::SQRT_2),
            (-1, 1, std::f32::consts::SQRT_2),
            (-1, -1, std::f32::consts::SQRT_2),
        ];

        let mut found = false;
        while let Some(Reverse((_f_bits, g_bits, cx, cz))) = open.pop() {
            let current = (cx, cz);
            let popped_g = f32::from_bits(g_bits);
            if let Some(&best_g) = g_score.get(&current)
                && popped_g > best_g
            {
                continue;
            }

            if current == goal_cell {
                found = true;
                break;
            }

            for (dx, dz, step_cost) in DIRS {
                let nx = cx + dx;
                let nz = cz + dz;
                if !self.in_cell_bounds(nx, nz) || self.is_cell_blocked(nx, nz, profile) {
                    continue;
                }
                // Prevent diagonal corner cutting across blocked orthogonal neighbors.
                if dx != 0
                    && dz != 0
                    && (self.is_cell_blocked(cx + dx, cz, profile)
                        || self.is_cell_blocked(cx, cz + dz, profile))
                {
                    continue;
                }

                let next = (nx, nz);
                let tentative_g = popped_g + step_cost;
                let is_better = g_score
                    .get(&next)
                    .is_none_or(|&prev_g| tentative_g < prev_g);
                if is_better {
                    came_from.insert(next, current);
                    g_score.insert(next, tentative_g);
                    let f = tentative_g + octile_heuristic(next, goal_cell);
                    open.push(Reverse((f.to_bits(), tentative_g.to_bits(), nx, nz)));
                }
            }
        }

        if !found {
            return None;
        }

        let mut raw_path = vec![goal_cell];
        let mut cursor = goal_cell;
        while let Some(&prev) = came_from.get(&cursor) {
            raw_path.push(prev);
            cursor = prev;
        }
        raw_path.reverse();

        let pruned = self.prune_path(&raw_path, profile);
        Some(
            pruned
                .into_iter()
                .map(|(gx, gz)| cell_to_world(gx, gz, start.y))
                .collect(),
        )
    }

    /// Returns the ID of the nearest dynamic blocking obstacle intersecting the XZ segment
    /// `start -> goal` after inflating the obstacle AABB by `profile.radius()`.
    pub fn blocking_dynamic_obstacle(
        &self,
        start: Vec3,
        goal: Vec3,
        profile: NavAgentProfile,
    ) -> Option<String> {
        let radius = profile.radius();
        let mut best: Option<(f32, &str)> = None;

        for (id, obs) in &self.obstacles {
            if !obs.dynamic || !is_obstacle_blocking(obs) {
                continue;
            }
            if let Some(t) = segment_aabb_xz_hit(
                start,
                goal,
                obs.min.x - radius,
                obs.max.x + radius,
                obs.min.z - radius,
                obs.max.z + radius,
            ) && best.is_none_or(|(best_t, _)| t < best_t)
            {
                best = Some((t, id.as_str()));
            }
        }

        best.map(|(_, id)| id.to_string())
    }

    fn mark_obstacle_dirty(&mut self, obs: &ObstacleAabb) {
        let min_gx = ((obs.min.x - MAX_PROFILE_RADIUS) / CELL_SIZE).floor() as i32;
        let max_gx = ((obs.max.x + MAX_PROFILE_RADIUS) / CELL_SIZE).floor() as i32;
        let min_gz = ((obs.min.z - MAX_PROFILE_RADIUS) / CELL_SIZE).floor() as i32;
        let max_gz = ((obs.max.z + MAX_PROFILE_RADIUS) / CELL_SIZE).floor() as i32;

        let (raw_min_tx, raw_min_tz) = cell_to_tile(min_gx, min_gz);
        let (raw_max_tx, raw_max_tz) = cell_to_tile(max_gx, max_gz);

        if raw_max_tx < self.min_tx
            || raw_min_tx > self.max_tx
            || raw_max_tz < self.min_tz
            || raw_min_tz > self.max_tz
        {
            return;
        }

        let tx0 = raw_min_tx.max(self.min_tx);
        let tx1 = raw_max_tx.min(self.max_tx);
        let tz0 = raw_min_tz.max(self.min_tz);
        let tz1 = raw_max_tz.min(self.max_tz);

        for tz in tz0..=tz1 {
            for tx in tx0..=tx1 {
                self.dirty_tiles.insert((tx, tz));
            }
        }
    }

    fn rebuild_tile(&self, tile_coord: (i32, i32)) -> NavTile {
        let mut tile = NavTile::default();
        let base_gx = tile_coord.0 * TILE_CELLS as i32;
        let base_gz = tile_coord.1 * TILE_CELLS as i32;

        let tile_min_x = base_gx as f32 * CELL_SIZE;
        let tile_min_z = base_gz as f32 * CELL_SIZE;
        let tile_max_x = tile_min_x + TILE_SIZE;
        let tile_max_z = tile_min_z + TILE_SIZE;

        let relevant: Vec<&ObstacleAabb> = self
            .obstacles
            .values()
            .filter(|obs| {
                is_obstacle_blocking(obs)
                    && obs.max.x + MAX_PROFILE_RADIUS >= tile_min_x
                    && obs.min.x - MAX_PROFILE_RADIUS <= tile_max_x
                    && obs.max.z + MAX_PROFILE_RADIUS >= tile_min_z
                    && obs.min.z - MAX_PROFILE_RADIUS <= tile_max_z
            })
            .collect();

        if relevant.is_empty() {
            return tile;
        }

        for lz in 0..TILE_CELLS {
            let cz = (base_gz + lz as i32) as f32 * CELL_SIZE + 0.5 * CELL_SIZE;
            for lx in 0..TILE_CELLS {
                let cx = (base_gx + lx as i32) as f32 * CELL_SIZE + 0.5 * CELL_SIZE;
                for profile in ALL_PROFILES {
                    let r = profile.radius();
                    let r_sq = r * r;
                    if relevant
                        .iter()
                        .any(|obs| circle_intersects_aabb_xz(cx, cz, r_sq, obs))
                    {
                        tile.set_blocked(lx, lz, profile);
                    }
                }
            }
        }

        tile
    }

    fn clamped_cell(&self, pos: Vec3) -> (i32, i32) {
        let gx = ((pos.x / CELL_SIZE).floor() as i32).clamp(self.min_gx, self.max_gx);
        let gz = ((pos.z / CELL_SIZE).floor() as i32).clamp(self.min_gz, self.max_gz);
        (gx, gz)
    }

    fn in_cell_bounds(&self, gx: i32, gz: i32) -> bool {
        gx >= self.min_gx && gx <= self.max_gx && gz >= self.min_gz && gz <= self.max_gz
    }

    fn is_cell_blocked(&self, gx: i32, gz: i32, profile: NavAgentProfile) -> bool {
        if !self.in_cell_bounds(gx, gz) {
            return true;
        }
        let tile_coord = cell_to_tile(gx, gz);
        let Some(tile) = self.tiles.get(&tile_coord) else {
            return false;
        };
        let lx = gx.rem_euclid(TILE_CELLS as i32) as usize;
        let lz = gz.rem_euclid(TILE_CELLS as i32) as usize;
        tile.is_blocked(lx, lz, profile)
    }

    fn prune_path(&self, raw_path: &[(i32, i32)], profile: NavAgentProfile) -> Vec<(i32, i32)> {
        if raw_path.len() <= 2 {
            return raw_path.to_vec();
        }
        let mut pruned = vec![raw_path[0]];
        let mut anchor = 0;
        while anchor < raw_path.len() - 1 {
            let mut next = anchor + 1;
            for candidate in (anchor + 2..raw_path.len()).rev() {
                if self.has_line_of_sight(raw_path[anchor], raw_path[candidate], profile) {
                    next = candidate;
                    break;
                }
            }
            pruned.push(raw_path[next]);
            anchor = next;
        }
        pruned
    }

    /// Supercover Bresenham visibility check forbidding diagonal corner cutting.
    fn has_line_of_sight(
        &self,
        a: (i32, i32),
        b: (i32, i32),
        profile: NavAgentProfile,
    ) -> bool {
        let dx = (b.0 - a.0).abs();
        let dz = (b.1 - a.1).abs();
        let sx = (b.0 - a.0).signum();
        let sz = (b.1 - a.1).signum();

        let mut x = a.0;
        let mut z = a.1;
        let mut err = dx - dz;

        while (x, z) != b {
            let e2 = 2 * err;
            let step_x = e2 > -dz;
            let step_z = e2 < dx;

            if step_x && step_z {
                if self.is_cell_blocked(x + sx, z, profile)
                    || self.is_cell_blocked(x, z + sz, profile)
                {
                    return false;
                }
                x += sx;
                z += sz;
                err += dx - dz;
            } else if step_x {
                x += sx;
                err -= dz;
            } else {
                z += sz;
                err += dx;
            }

            if self.is_cell_blocked(x, z, profile) {
                return false;
            }
        }
        true
    }
}

fn is_obstacle_blocking(obs: &ObstacleAabb) -> bool {
    obs.max.y > FLOOR_IGNORE_MAX_Y
}

fn cell_to_tile(gx: i32, gz: i32) -> (i32, i32) {
    (
        gx.div_euclid(TILE_CELLS as i32),
        gz.div_euclid(TILE_CELLS as i32),
    )
}

fn cell_to_world(gx: i32, gz: i32, y: f32) -> Vec3 {
    Vec3::new(
        (gx as f32 + 0.5) * CELL_SIZE,
        y,
        (gz as f32 + 0.5) * CELL_SIZE,
    )
}

fn octile_heuristic(a: (i32, i32), b: (i32, i32)) -> f32 {
    let dx = (a.0 - b.0).unsigned_abs() as f32;
    let dz = (a.1 - b.1).unsigned_abs() as f32;
    let (min_d, max_d) = if dx < dz { (dx, dz) } else { (dz, dx) };
    (max_d - min_d) + min_d * std::f32::consts::SQRT_2
}

fn circle_intersects_aabb_xz(cx: f32, cz: f32, radius_sq: f32, obs: &ObstacleAabb) -> bool {
    let nearest_x = cx.clamp(obs.min.x, obs.max.x);
    let nearest_z = cz.clamp(obs.min.z, obs.max.z);
    let dx = cx - nearest_x;
    let dz = cz - nearest_z;
    dx * dx + dz * dz < radius_sq
}

fn segment_aabb_xz_hit(
    start: Vec3,
    goal: Vec3,
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
) -> Option<f32> {
    let dx = goal.x - start.x;
    let dz = goal.z - start.z;
    let mut t_enter = 0.0_f32;
    let mut t_exit = 1.0_f32;

    if dx.abs() <= f32::EPSILON {
        if start.x < min_x || start.x > max_x {
            return None;
        }
    } else {
        let inv = 1.0 / dx;
        let mut t1 = (min_x - start.x) * inv;
        let mut t2 = (max_x - start.x) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_enter = t_enter.max(t1);
        t_exit = t_exit.min(t2);
        if t_enter > t_exit {
            return None;
        }
    }

    if dz.abs() <= f32::EPSILON {
        if start.z < min_z || start.z > max_z {
            return None;
        }
    } else {
        let inv = 1.0 / dz;
        let mut t1 = (min_z - start.z) * inv;
        let mut t2 = (max_z - start.z) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_enter = t_enter.max(t1);
        t_exit = t_exit.min(t2);
        if t_enter > t_exit {
            return None;
        }
    }

    if t_exit >= 0.0 && t_enter <= 1.0 {
        Some(t_enter.max(0.0))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_doorway_carves_open_after_remove_and_dirty_processing() {
        let mut grid = NavGrid::new(Vec3::new(-8.0, 0.0, -8.0), Vec3::new(8.0, 4.0, 8.0));

        // Thin floor slab should never block navigation.
        grid.add_obstacle_aabb(
            "floor",
            Vec3::new(-8.0, -0.2, -8.0),
            Vec3::new(8.0, 0.0, 8.0),
            false,
        );
        // Wall spanning X with a doorway gap from x = -1.0 to x = 1.0.
        grid.add_obstacle_aabb(
            "wall_left",
            Vec3::new(-8.0, 0.0, -0.25),
            Vec3::new(-1.0, 3.0, 0.25),
            false,
        );
        grid.add_obstacle_aabb(
            "wall_right",
            Vec3::new(1.0, 0.0, -0.25),
            Vec3::new(8.0, 3.0, 0.25),
            false,
        );
        // Dynamic barricade sealing the doorway.
        grid.add_obstacle_aabb(
            "door_barricade",
            Vec3::new(-1.1, 0.0, -0.25),
            Vec3::new(1.1, 2.2, 0.25),
            true,
        );

        assert!(grid.dirty_tile_count() > 0);
        grid.process_dirty_tiles(usize::MAX);
        assert_eq!(grid.dirty_tile_count(), 0);

        let start = Vec3::new(0.25, 1.0, -3.25);
        let goal = Vec3::new(0.25, 1.0, 3.25);
        assert!(grid.find_path(start, goal, NavAgentProfile::Human).is_none());

        assert!(grid.remove_obstacle("door_barricade"));
        assert!(grid.dirty_tile_count() > 0);
        let processed = grid.process_dirty_tiles(usize::MAX);
        assert!(processed > 0);

        let path = grid
            .find_path(start, goal, NavAgentProfile::Human)
            .expect("doorway should be navigable once barricade is removed");
        assert!(path.len() >= 2);
        assert!(path.iter().all(|p| (p.y - start.y).abs() < 1e-5));
    }

    #[test]
    fn multi_agent_clearance_respects_drone_vs_stalker_radius() {
        let mut grid = NavGrid::new(Vec3::new(0.0, 0.0, -8.0), Vec3::new(8.0, 4.0, 8.0));

        // Gap centered at cell center x = 4.25 spanning [3.75, 4.75] (width = 1.0 m,
        // so clearance from cell center 4.25 to either wall is 0.50 m).
        // Drone (0.35) and Human (0.40) fit; Stalker (0.55) is blocked.
        grid.add_obstacle_aabb(
            "wall_left",
            Vec3::new(0.0, 0.0, -0.25),
            Vec3::new(3.75, 3.2, 0.25),
            false,
        );
        grid.add_obstacle_aabb(
            "wall_right",
            Vec3::new(4.75, 0.0, -0.25),
            Vec3::new(8.0, 3.2, 0.25),
            false,
        );
        grid.process_dirty_tiles(usize::MAX);

        let gap_center = Vec3::new(4.25, 0.0, 0.25);
        assert!(!grid.is_blocked(gap_center, NavAgentProfile::Drone));
        assert!(!grid.is_blocked(gap_center, NavAgentProfile::Human));
        assert!(grid.is_blocked(gap_center, NavAgentProfile::Stalker));

        let start = Vec3::new(4.25, 0.0, -3.25);
        let goal = Vec3::new(4.25, 0.0, 3.25);
        assert!(grid.find_path(start, goal, NavAgentProfile::Drone).is_some());
        assert!(grid.find_path(start, goal, NavAgentProfile::Human).is_some());
        assert!(grid.find_path(start, goal, NavAgentProfile::Stalker).is_none());
    }

    #[test]
    fn blocking_dynamic_obstacle_detects_nearest_dynamic_barricade() {
        let mut grid = NavGrid::new(Vec3::new(-8.0, 0.0, -8.0), Vec3::new(8.0, 4.0, 8.0));

        grid.add_obstacle_aabb(
            "static_pillar",
            Vec3::new(-0.5, 0.0, 0.5),
            Vec3::new(0.5, 3.0, 1.0),
            false,
        );
        grid.add_obstacle_aabb(
            "far_barricade",
            Vec3::new(-1.0, 0.0, 3.0),
            Vec3::new(1.0, 2.0, 3.4),
            true,
        );
        grid.add_obstacle_aabb(
            "near_barricade",
            Vec3::new(-1.0, 0.0, 1.5),
            Vec3::new(1.0, 2.0, 1.8),
            true,
        );

        let blocker = grid.blocking_dynamic_obstacle(
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(0.0, 0.0, 5.0),
            NavAgentProfile::Stalker,
        );
        assert_eq!(blocker.as_deref(), Some("near_barricade"));

        assert_eq!(
            grid.blocking_dynamic_obstacle(
                Vec3::new(4.0, 0.0, -2.0),
                Vec3::new(4.0, 0.0, 5.0),
                NavAgentProfile::Human,
            ),
            None
        );
    }

    #[test]
    fn dirty_tile_budget_processes_deterministically() {
        let mut grid = NavGrid::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(24.0, 4.0, 8.0));
        grid.add_obstacle_aabb(
            "wide_wall",
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(22.0, 2.5, 2.0),
            false,
        );
        assert_eq!(grid.dirty_tile_count(), 3);
        assert_eq!(grid.process_dirty_tiles(2), 2);
        assert_eq!(grid.dirty_tile_count(), 1);
        assert_eq!(grid.process_dirty_tiles(2), 1);
        assert_eq!(grid.dirty_tile_count(), 0);
    }
}
