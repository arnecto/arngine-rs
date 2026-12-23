//! The wheel model of rapier's vehicle controller (`WheelModel::Library`): ray casts,
//! suspension and tyres are the library's.

use rapier3d::control::{DynamicRayCastVehicleController, WheelTuning};
use rapier3d::prelude::{PhysicsWorld, QueryFilter, RigidBodyHandle, Vector};

use super::{WHEEL_COUNT, WHEEL_RADIUS, WheelCommand, WheelState, is_front, to_vector};
use crate::car_params::{SuspensionParams, TyreParams};
use crate::sim::DT;
use glam::Vec3;

/// The library hard-codes this share of the rolling moment of the side forces, which hides
/// the roll; `apply_body_roll` adds the rest up to `tyres.roll_influence`.
const LIBRARY_ROLL_INFLUENCE: f32 = 0.1;

pub(super) struct LibraryWheels {
    controller: DynamicRayCastVehicleController,
}

impl LibraryWheels {
    /// Wheels at `mountings` (car frame), rolled as far as `wheels` say.
    pub(super) fn new(
        chassis: RigidBodyHandle,
        suspension: &SuspensionParams,
        mountings: &[Vec3; WHEEL_COUNT],
        wheels: &[WheelState; WHEEL_COUNT],
    ) -> Self {
        let tuning = WheelTuning {
            suspension_stiffness: suspension.stiffness_per_s2,
            suspension_compression: suspension.damping_compression_per_s,
            suspension_damping: suspension.damping_relaxation_per_s,
            max_suspension_travel: suspension.travel_m,
            max_suspension_force: suspension.max_force_n,
            ..WheelTuning::default()
        };
        let mut controller = DynamicRayCastVehicleController::new(chassis);
        for (&mounting, state) in mountings.iter().zip(wheels) {
            let wheel = controller.add_wheel(
                to_vector(mounting),
                -Vector::Y,
                Vector::Z,
                suspension.rest_length_m,
                WHEEL_RADIUS,
                &tuning,
            );
            wheel.rotation = state.rotation;
        }
        Self { controller }
    }

    pub(super) fn set_suspension(&mut self, suspension: &SuspensionParams) {
        for wheel in self.controller.wheels_mut() {
            wheel.suspension_rest_length = suspension.rest_length_m;
            wheel.max_suspension_travel = suspension.travel_m;
            wheel.suspension_stiffness = suspension.stiffness_per_s2;
            wheel.damping_compression = suspension.damping_compression_per_s;
            wheel.damping_relaxation = suspension.damping_relaxation_per_s;
            wheel.max_suspension_force = suspension.max_force_n;
        }
    }

    pub(super) fn set_mountings(&mut self, mountings: &[Vec3; WHEEL_COUNT]) {
        for (wheel, &upper) in self.controller.wheels_mut().iter_mut().zip(mountings) {
            wheel.chassis_connection_point_cs = to_vector(upper);
        }
    }

    /// Applies the forces of all wheels for one step, but not the bump stops, and writes
    /// what the wheels found to `wheels`.
    pub(super) fn update(
        &mut self,
        world: &mut PhysicsWorld,
        commands: &[WheelCommand; WHEEL_COUNT],
        tyres: &TyreParams,
        wheels: &mut [WheelState; WHEEL_COUNT],
    ) {
        let driven = self.controller.wheels_mut().iter_mut().zip(commands);
        for (index, (wheel, command)) in driven.enumerate() {
            wheel.steering = command.steering;
            // The library ignores the brake of a wheel with a non-zero engine force.
            wheel.engine_force = command.drive_n;
            wheel.brake = command.brake_ns;
            wheel.friction_slip = match (is_front(index), command.held) {
                (true, _) => tyres.front_grip,
                (false, false) => tyres.rear_grip,
                (false, true) => tyres.handbrake_rear_grip,
            };
        }
        let queries = world.broad_phase.as_query_pipeline_mut(
            world.narrow_phase.query_dispatcher(),
            &mut world.bodies,
            &mut world.colliders,
            // The wheels stand on the scene only: not on the car or on fallen parts.
            QueryFilter::only_fixed(),
        );
        self.controller.update_vehicle(DT, queries);
        self.apply_body_roll(world, tyres.roll_influence);
        for (state, wheel) in wheels.iter_mut().zip(self.controller.wheels()) {
            let hit = wheel.raycast_info();
            *state = WheelState {
                on_ground: hit.is_in_contact,
                mounting: hit.hard_point_ws,
                contact: hit.contact_point_ws,
                normal: hit.contact_normal_ws,
                down: wheel.suspension(),
                axle: wheel.axle(),
                length: hit.suspension_length,
                rotation: wheel.rotation,
                steering: wheel.steering,
                // Known to the library only.
                rolled: 0.0,
            };
        }
    }

    /// Adds the part of the tyres' rolling moment that the library leaves out.
    fn apply_body_roll(&self, world: &mut PhysicsWorld, roll_influence: f32) {
        let body = &mut world.bodies[self.controller.chassis];
        let up = *body.rotation() * Vector::Y;
        let centre = body.center_of_mass();
        let mut torque = Vector::ZERO;
        for wheel in self.controller.wheels() {
            if wheel.side_impulse == 0.0 {
                continue;
            }
            let contact = wheel.raycast_info();
            let normal = contact.contact_normal_ws;
            let side = (wheel.axle() - normal * wheel.axle().dot(normal)).normalize_or_zero();
            let lever = up * up.dot(contact.contact_point_ws - centre);
            torque += (lever * (roll_influence - LIBRARY_ROLL_INFLUENCE))
                .cross(side * wheel.side_impulse);
        }
        body.apply_torque_impulse(torque, false);
    }
}
