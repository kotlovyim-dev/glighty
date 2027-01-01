//! Deterministic physics backend (`rapier3d`), weighted third-person character
//! movement with sprint/crouch stamina, and spring-arm camera wall pull-in.

use std::collections::BTreeMap;

use rapier3d::control::KinematicCharacterController;
use rapier3d::prelude::*;
use uc_core::{EntityId, FIXED_DT, Vec3};
use uc_ecs::{InputFrame, World};

pub const PLAYER_RADIUS: f32 = 0.32;
pub const PLAYER_STAND_HEIGHT: f32 = 1.80;
pub const PLAYER_CROUCH_HEIGHT: f32 = 1.10;

pub const WALK_SPEED: f32 = 3.8;
pub const CROUCH_SPEED: f32 = 1.9;
pub const SPRINT_SPEED: f32 = 6.2;
/// Change of speed in m/s². A sprint takes a quarter of a second to build up and a fifth to
/// stop, and at full speed a sharp turn swings out by about a meter and a half.
pub const WALK_ACCEL: f32 = 34.0;
pub const SPRINT_ACCEL: f32 = 25.0;
pub const BRAKE: f32 = 31.0;
pub const GRAVITY: f32 = 18.0;
pub const STAMINA_DRAIN_PER_SEC: f32 = 24.0;
pub const STAMINA_REGEN_PER_SEC: f32 = 16.0;

/// Raycast result returned by [`PhysicsBackend`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Abstract physics boundary so `rapier3d` can be swapped (e.g., to JoltPhysics) if needed.
pub trait PhysicsBackend {
    fn add_static_box(&mut self, center: Vec3, half_extents: Vec3);
    fn add_removable_box(&mut self, id: &str, center: Vec3, half_extents: Vec3);
    fn remove_collider(&mut self, id: &str) -> bool;
    fn add_static_cylinder(&mut self, center: Vec3, radius: f32, half_height: f32);
    fn move_character(
        &mut self,
        foot_pos: Vec3,
        half_height: f32,
        radius: f32,
        desired_displacement: Vec3,
        dt: f32,
    ) -> (Vec3, bool);
    fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RayHit>;
    fn step(&mut self, dt: f32);
}

/// `rapier3d`-backed implementation of [`PhysicsBackend`].
pub struct RapierPhysics {
    gravity: Vector<f32>,
    integration_parameters: IntegrationParameters,
    physics_pipeline: PhysicsPipeline,
    island_manager: IslandManager,
    broad_phase: DefaultBroadPhase,
    narrow_phase: NarrowPhase,
    impulse_joint_set: ImpulseJointSet,
    multibody_joint_set: MultibodyJointSet,
    ccd_solver: CCDSolver,
    query_pipeline: QueryPipeline,
    rigid_body_set: RigidBodySet,
    collider_set: ColliderSet,
    named_bodies: BTreeMap<String, RigidBodyHandle>,
    dirty_queries: bool,
}

impl RapierPhysics {
    pub fn new() -> Self {
        let params = IntegrationParameters {
            dt: FIXED_DT,
            ..Default::default()
        };
        Self {
            gravity: vector![0.0, -GRAVITY, 0.0],
            integration_parameters: params,
            physics_pipeline: PhysicsPipeline::new(),
            island_manager: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            impulse_joint_set: ImpulseJointSet::new(),
            multibody_joint_set: MultibodyJointSet::new(),
            ccd_solver: CCDSolver::new(),
            query_pipeline: QueryPipeline::new(),
            rigid_body_set: RigidBodySet::new(),
            collider_set: ColliderSet::new(),
            named_bodies: BTreeMap::new(),
            dirty_queries: true,
        }
    }

    /// A walkable slab turned around the west-east axis, for stairs.
    pub fn add_slope(&mut self, center: Vec3, half_extents: Vec3, turn: f32) {
        let body = RigidBodyBuilder::fixed()
            .translation(vector![center.x, center.y, center.z])
            .rotation(vector![turn, 0.0, 0.0])
            .build();
        let handle = self.rigid_body_set.insert(body);
        let slab = ColliderBuilder::cuboid(half_extents.x, half_extents.y, half_extents.z).build();
        self.collider_set
            .insert_with_parent(slab, handle, &mut self.rigid_body_set);
        self.dirty_queries = true;
    }

    pub fn refresh_queries(&mut self) {
        self.ensure_queries_updated();
    }

    fn ensure_queries_updated(&mut self) {
        if self.dirty_queries {
            self.query_pipeline.update(&self.collider_set);
            self.dirty_queries = false;
        }
    }
}

impl Default for RapierPhysics {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsBackend for RapierPhysics {
    fn add_static_box(&mut self, center: Vec3, half_extents: Vec3) {
        let rb = RigidBodyBuilder::fixed()
            .translation(vector![center.x, center.y, center.z])
            .build();
        let handle = self.rigid_body_set.insert(rb);
        let collider =
            ColliderBuilder::cuboid(half_extents.x, half_extents.y, half_extents.z).build();
        self.collider_set
            .insert_with_parent(collider, handle, &mut self.rigid_body_set);
        self.dirty_queries = true;
    }

    fn add_removable_box(&mut self, id: &str, center: Vec3, half_extents: Vec3) {
        self.remove_collider(id);
        let rb = RigidBodyBuilder::fixed()
            .translation(vector![center.x, center.y, center.z])
            .build();
        let handle = self.rigid_body_set.insert(rb);
        let collider =
            ColliderBuilder::cuboid(half_extents.x, half_extents.y, half_extents.z).build();
        self.collider_set
            .insert_with_parent(collider, handle, &mut self.rigid_body_set);
        self.named_bodies.insert(id.to_string(), handle);
        self.dirty_queries = true;
    }

    fn remove_collider(&mut self, id: &str) -> bool {
        if let Some(handle) = self.named_bodies.remove(id) {
            self.rigid_body_set.remove(
                handle,
                &mut self.island_manager,
                &mut self.collider_set,
                &mut self.impulse_joint_set,
                &mut self.multibody_joint_set,
                true,
            );
            self.dirty_queries = true;
            true
        } else {
            false
        }
    }

    fn add_static_cylinder(&mut self, center: Vec3, radius: f32, half_height: f32) {
        let rb = RigidBodyBuilder::fixed()
            .translation(vector![center.x, center.y, center.z])
            .build();
        let handle = self.rigid_body_set.insert(rb);
        let collider = ColliderBuilder::cylinder(half_height, radius).build();
        self.collider_set
            .insert_with_parent(collider, handle, &mut self.rigid_body_set);
        self.dirty_queries = true;
    }

    fn move_character(
        &mut self,
        foot_pos: Vec3,
        half_height: f32,
        radius: f32,
        desired_displacement: Vec3,
        dt: f32,
    ) -> (Vec3, bool) {
        self.ensure_queries_updated();
        let cyl_half = (half_height - radius).max(0.05);
        let shape = Capsule::new_y(cyl_half, radius);
        let center_y = foot_pos.y + half_height;
        let shape_pos = Isometry::translation(foot_pos.x, center_y, foot_pos.z);

        let controller = KinematicCharacterController {
            snap_to_ground: Some(rapier3d::control::CharacterLength::Absolute(0.15)),
            ..Default::default()
        };
        let result = controller.move_shape(
            dt,
            &self.rigid_body_set,
            &self.collider_set,
            &self.query_pipeline,
            &shape,
            &shape_pos,
            vector![
                desired_displacement.x,
                desired_displacement.y,
                desired_displacement.z
            ],
            QueryFilter::default(),
            |_| {},
        );
        let t = result.translation;
        (
            Vec3::new(foot_pos.x + t.x, foot_pos.y + t.y, foot_pos.z + t.z),
            result.grounded,
        )
    }

    fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<RayHit> {
        let len = dir.length();
        if len <= f32::EPSILON {
            return None;
        }
        let n = dir / len;
        let ray = Ray::new(point![origin.x, origin.y, origin.z], vector![n.x, n.y, n.z]);
        let (_handle, hit) = self.query_pipeline.cast_ray_and_get_normal(
            &self.rigid_body_set,
            &self.collider_set,
            &ray,
            max_dist,
            true,
            QueryFilter::default(),
        )?;
        let pt = ray.point_at(hit.time_of_impact);
        Some(RayHit {
            distance: hit.time_of_impact,
            point: Vec3::new(pt.x, pt.y, pt.z),
            normal: Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z),
        })
    }

    fn step(&mut self, dt: f32) {
        self.integration_parameters.dt = dt;
        self.physics_pipeline.step(
            &self.gravity,
            &self.integration_parameters,
            &mut self.island_manager,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.rigid_body_set,
            &mut self.collider_set,
            &mut self.impulse_joint_set,
            &mut self.multibody_joint_set,
            &mut self.ccd_solver,
            Some(&mut self.query_pipeline),
            &(),
            &(),
        );
        self.dirty_queries = false;
    }
}

/// True when a standing player fits above `foot_pos`: checks the middle and eight points
/// around the capsule, so a low beam that only touches a shoulder still counts.
pub fn has_standing_headroom(physics: &impl PhysicsBackend, foot_pos: Vec3) -> bool {
    let start_y = PLAYER_CROUCH_HEIGHT - 0.15;
    let reach = PLAYER_STAND_HEIGHT + 0.03 - start_y;
    let edge = PLAYER_RADIUS * 0.95;
    let diagonal = edge * std::f32::consts::FRAC_1_SQRT_2;
    [
        (0.0, 0.0),
        (edge, 0.0),
        (-edge, 0.0),
        (0.0, edge),
        (0.0, -edge),
        (diagonal, diagonal),
        (diagonal, -diagonal),
        (-diagonal, diagonal),
        (-diagonal, -diagonal),
    ]
    .into_iter()
    .all(|(dx, dz)| {
        let origin = foot_pos + Vec3::new(dx, start_y, dz);
        physics.raycast(origin, Vec3::Y, reach).is_none()
    })
}

/// Steps the primary player entity with weighted acceleration, stamina, and crouch height.
pub fn step_player_movement(
    world: &mut World,
    physics: &mut impl PhysicsBackend,
    player_id: EntityId,
    input: InputFrame,
    dt: f32,
) {
    let (mut tf, mut vel, mut state) = match (
        world.transforms.get(&player_id).copied(),
        world.velocities.get(&player_id).copied(),
        world.players.get(&player_id).cloned(),
    ) {
        (Some(t), Some(v), Some(s)) => (t, v, s),
        _ => return,
    };

    state.yaw += input.look_delta[0];
    state.pitch = (state.pitch + input.look_delta[1]).clamp(-1.1, 0.9);
    if input.toggle_lantern {
        state.lantern_lit = !state.lantern_lit;
    }

    // Letting go of crouch under something low keeps the player down until there is headroom.
    state.crouching =
        input.crouch || (state.crouching && !has_standing_headroom(physics, tf.position));
    let raw_move = Vec3::new(input.move_axis[0], 0.0, input.move_axis[1]);
    let moving = raw_move.length_squared() > 0.001;
    let can_sprint = input.sprint && !state.crouching && moving && state.stamina > 2.0;
    state.sprinting = can_sprint;

    if state.sprinting {
        state.stamina = (state.stamina - STAMINA_DRAIN_PER_SEC * dt).max(0.0);
    } else {
        state.stamina = (state.stamina + STAMINA_REGEN_PER_SEC * dt).min(state.max_stamina);
    }

    let max_speed = if state.crouching {
        CROUCH_SPEED
    } else if state.sprinting {
        SPRINT_SPEED
    } else {
        WALK_SPEED
    };

    let forward = Vec3::new(-state.yaw.sin(), 0.0, -state.yaw.cos());
    let right = Vec3::new(state.yaw.cos(), 0.0, -state.yaw.sin());
    let wish_dir = if moving {
        (right * input.move_axis[0] + forward * input.move_axis[1]).normalize_or_zero()
    } else {
        Vec3::ZERO
    };
    let target_horiz = wish_dir * max_speed;
    let current_horiz = Vec3::new(vel.0.x, 0.0, vel.0.z);
    let fast = current_horiz.length() > WALK_SPEED + 0.5;
    let rate = if !moving {
        BRAKE
    } else if state.sprinting || fast {
        SPRINT_ACCEL
    } else {
        WALK_ACCEL
    };
    let change = target_horiz - current_horiz;
    let next_horiz = current_horiz + change.clamp_length_max(rate * dt);

    let next_y_vel = (vel.0.y - GRAVITY * dt).max(-20.0);
    let desired = Vec3::new(next_horiz.x * dt, next_y_vel * dt, next_horiz.z * dt);

    let total_height = if state.crouching {
        PLAYER_CROUCH_HEIGHT
    } else {
        PLAYER_STAND_HEIGHT
    };
    let half_height = total_height * 0.5;
    let (new_foot_pos, grounded) =
        physics.move_character(tf.position, half_height, PLAYER_RADIUS, desired, dt);

    tf.position = new_foot_pos;
    tf.rotation = uc_core::Quat::from_rotation_y(state.yaw);
    tf.scale = Vec3::new(1.0, total_height / PLAYER_STAND_HEIGHT, 1.0);
    vel.0 = Vec3::new(
        next_horiz.x,
        if grounded { 0.0 } else { next_y_vel },
        next_horiz.z,
    );

    world.transforms.insert(player_id, tf);
    world.velocities.insert(player_id, vel);
    world.players.insert(player_id, state);
}

/// Over-the-shoulder third-person spring camera with wall pull-in raycasting.
#[derive(Clone, Debug)]
pub struct SpringCamera {
    pub arm_length: f32,
    pub shoulder_offset: f32,
    pub pivot_height: f32,
    pub current_pos: Vec3,
    pub initialized: bool,
}

impl Default for SpringCamera {
    fn default() -> Self {
        Self {
            arm_length: 3.1,
            shoulder_offset: 0.62,
            pivot_height: 1.55,
            current_pos: Vec3::new(0.0, 2.0, 4.0),
            initialized: false,
        }
    }
}

impl SpringCamera {
    /// Solves the camera eye and look-at target, pulling inward against walls via raycast.
    pub fn solve(
        &mut self,
        physics: &impl PhysicsBackend,
        player_pos: Vec3,
        yaw: f32,
        pitch: f32,
        crouching: bool,
        dt: f32,
    ) -> (Vec3, Vec3) {
        let height = if crouching { 1.0 } else { self.pivot_height };
        let forward = Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        )
        .normalize_or_zero();
        let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let pivot = player_pos + Vec3::new(0.0, height, 0.0) + right * self.shoulder_offset;

        let desired_dir = -forward;
        let max_dist = self.arm_length;
        let pull_dist = if let Some(hit) = physics.raycast(pivot, desired_dir, max_dist) {
            (hit.distance - 0.22).max(0.45)
        } else {
            max_dist
        };
        let target_pos = pivot + desired_dir * pull_dist;
        if !self.initialized {
            self.current_pos = target_pos;
            self.initialized = true;
        } else {
            let k = (14.0 * dt).clamp(0.0, 1.0);
            self.current_pos = self.current_pos.lerp(target_pos, k);
        }
        let look_at = pivot + forward * 4.5;
        (self.current_pos, look_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uc_core::WorldId;
    use uc_ecs::{PlayerState, Transform3D, Velocity};

    #[test]
    fn player_cannot_stand_up_under_a_low_ceiling() {
        let mut physics = RapierPhysics::new();
        physics.add_static_box(Vec3::new(0.0, -0.25, 0.0), Vec3::new(10.0, 0.25, 10.0));
        // Slab with its underside at 1.3 m, over z in [-1, 1].
        physics.add_static_box(Vec3::new(0.0, 1.5, 0.0), Vec3::new(2.0, 0.2, 1.0));

        let mut world = World::new(WorldId(1));
        let pid = world.spawn(Transform3D::from_translation(Vec3::ZERO));
        world.velocities.insert(pid, Velocity::default());
        world.players.insert(
            pid,
            PlayerState {
                crouching: true,
                ..Default::default()
            },
        );
        physics.refresh_queries();
        let release = InputFrame::default();
        for _ in 0..30 {
            step_player_movement(&mut world, &mut physics, pid, release, FIXED_DT);
        }
        assert!(world.players[&pid].crouching, "stood up inside the slab");

        // Walk out along -Z; the player rises by themself once clear.
        let walk = InputFrame {
            move_axis: [0.0, 1.0],
            ..Default::default()
        };
        for _ in 0..120 {
            step_player_movement(&mut world, &mut physics, pid, walk, FIXED_DT);
        }
        assert!(world.transforms[&pid].position.z < -1.3);
        assert!(!world.players[&pid].crouching);
    }
}
