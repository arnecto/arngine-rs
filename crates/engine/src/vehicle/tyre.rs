//! The tyres of the engine's own wheel model (spec section 3.12, "Own tyre model").
//!
//! Between the wheel and the ground sits a patch of rubber that bends: it is dragged along
//! by the sliding of the tyre over the ground and straightens as the wheel rolls on and
//! puts fresh rubber down. Its bend (m) is the only state, and the force is a spring's, so
//! that one rule covers everything: a rolling tyre gets the force of the slip curve after a
//! short distance (the relaxation length), a locked one the sliding force against the way
//! it slides, and a parked one is held by its bent rubber without creeping.
//!
//! The force of a step is worked out from the speeds at the end of that step, which it
//! changes itself (an implicit step), and the four wheels, which hold one body, are solved
//! together. So a tyre never does more than stop its own slip, however stiff it is.
//!
//! Only `+ - * /` and square roots, in a fixed order.

use rapier3d::prelude::{RigidBody, Vector};

use super::{WHEEL_COUNT, WheelCommand, WheelState, is_front};
use crate::car_params::{CarParams, OwnTyreParams};
use crate::sim::DT;

/// Rounds over the wheels. The rubber gives way, so few are needed.
const ROUNDS: usize = 10;
/// The most of the grip that engine and brakes may take, as a careful driver would: the
/// rest is left for the side force.
const PEDAL_SHARE: f32 = 0.95;
/// A tyre that hardly rolls keeps its best grip until it slides at about this speed (m/s),
/// times the peak slip.
const LETTING_GO: f32 = 2.0;

/// Indices of the two directions of a tyre: forwards and to the right.
const ALONG: usize = 0;
const ACROSS: usize = 1;

/// The slip curve: share of the grip against the slip, where 1 is the slip with the most
/// grip. It rises `steepness` times as steeply as the straight line to the peak, is 1 at the
/// peak and falls towards `slide`.
#[derive(Clone, Copy, Debug)]
pub(super) struct SlipCurve {
    steepness: f32,
    /// 1 / (1 - slide).
    fall: f32,
}

impl SlipCurve {
    pub(super) fn new(tyres: &OwnTyreParams) -> Self {
        Self {
            steepness: tyres.steepness,
            fall: 1.0 / (1.0 - tyres.slide_share),
        }
    }

    /// The share of the grip at `slip`, divided by `slip`. The same as
    /// `1 - (slip - 1)^2 / (1 + (steepness - 2) slip + fall slip^2)` over `slip`, without a
    /// division by 0.
    fn over_slip(self, slip: f32) -> f32 {
        (self.steepness + (self.fall - 1.0) * slip)
            / (1.0 + ((self.steepness - 2.0) + self.fall * slip) * slip)
    }
}

/// What a tyre remembers: how far its rubber is bent forwards and to the right (m), seen
/// from the wheel. The force on the car is against it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct TyreState {
    bend: [f32; 2],
}

/// One direction in which a tyre pushes the body.
#[derive(Clone, Copy)]
struct Axis {
    direction: Vector,
    /// From the centre of mass to where the force acts.
    arm: Vector,
    /// Turning speed that a unit impulse gives the body.
    turn: Vector,
    /// Speed along `direction` that a unit impulse gives.
    response: f32,
}

impl Axis {
    fn new(body: &RigidBody, direction: Vector, arm: Vector) -> Self {
        let properties = body.mass_properties();
        let turn = properties.effective_world_inv_inertia * arm.cross(direction);
        Self {
            direction,
            arm,
            turn,
            response: properties.local_mprops.inv_mass + turn.cross(arm).dot(direction),
        }
    }
}

/// The velocity of the body while the wheels are solved for.
struct Motion {
    linear: Vector,
    angular: Vector,
    inverse_mass: f32,
}

impl Motion {
    fn along(&self, axis: &Axis) -> f32 {
        (self.linear + self.angular.cross(axis.arm)).dot(axis.direction)
    }

    fn push(&mut self, axis: &Axis, impulse: f32) {
        self.linear += axis.direction * (self.inverse_mass * impulse);
        self.angular += axis.turn * impulse;
    }
}

/// How the rubber of the tyres of an axle behaves, from the car data.
#[derive(Clone, Copy)]
struct Rubber {
    curve: SlipCurve,
    /// Ratio of sideways to rolling speed with the most grip.
    peak_slip: f32,
    /// Bend at which a tyre has its full grip (m).
    full_bend: f32,
}

impl Rubber {
    fn new(tyres: &OwnTyreParams, peak_slip: f32) -> Self {
        Self {
            curve: SlipCurve::new(tyres),
            peak_slip,
            full_bend: tyres.relaxation_length_m * peak_slip / tyres.steepness,
        }
    }

    /// By what factor the rubber straightens in a step in which the tyre slides at `sliding`
    /// and rolls at `rolling` (m/s): just so fast that sliding and rolling on like this
    /// ends in the bend that gives the force of the slip curve.
    fn kept(&self, sliding: f32, rolling: f32) -> f32 {
        // Where the tyre hardly rolls the ratio of the speeds says nothing.
        let most = 1.0 + sliding / (LETTING_GO * self.peak_slip);
        let at_peak = rolling * self.peak_slip;
        let (slip, per_slip) = if sliding < at_peak * most {
            (sliding / at_peak, at_peak)
        } else {
            (most, sliding / most)
        };
        1.0 / (1.0 + per_slip * DT / (self.full_bend * self.curve.over_slip(slip)))
    }
}

/// One tyre on the ground during the solving.
struct Patch {
    rubber: Rubber,
    along: Axis,
    across: Axis,
    /// The most that the tyre can push (N s).
    grip: f32,
    /// Given impulses, forwards and to the right (N s).
    impulse: [f32; 2],
    bend: [f32; 2],
    command: WheelCommand,
}

impl Patch {
    fn new(
        body: &RigidBody,
        wheel: &WheelState,
        command: WheelCommand,
        grip: f32,
        rubber: Rubber,
        roll_influence: f32,
        state: &TyreState,
    ) -> Self {
        let across = (wheel.axle - wheel.normal * wheel.axle.dot(wheel.normal)).normalize_or_zero();
        let along = wheel.normal.cross(across);
        let arm = wheel.contact - body.center_of_mass();
        // The side force acts higher up than the ground, so that it rolls the body less. The
        // slip is measured there too: a force that acts where its speed is measured cannot
        // add energy.
        let up = *body.rotation() * Vector::Y;
        let raised = arm - up * (up.dot(arm) * (1.0 - roll_influence));
        Self {
            rubber,
            along: Axis::new(body, along, arm),
            across: Axis::new(body, across, raised),
            grip,
            impulse: [0.0; 2],
            bend: state.bend,
            command,
        }
    }

    /// One round: sets both impulses to what fits the present speeds of the body.
    fn solve(&mut self, motion: &mut Motion) {
        let rubber = self.rubber;
        let spring = self.grip / rubber.full_bend;
        if self.command.held {
            // It does not roll: all its motion over the ground is sliding.
            let (x, y) = (motion.along(&self.along), motion.along(&self.across));
            let spring = spring * rubber.kept((x * x + y * y).sqrt(), 0.0);
            let x = self.wanted(ALONG, spring, motion);
            self.set(ALONG, x, motion);
            let y = self.wanted(ACROSS, spring, motion);
            let size = (x * x + y * y).sqrt();
            let share = if size > self.grip {
                self.grip / size
            } else {
                1.0
            };
            self.set(ALONG, x * share, motion);
            self.set(ACROSS, y * share, motion);
            return;
        }
        // The pedals. The wheel has no spin of its own yet: it always takes their force up,
        // as far as there is grip.
        let most = self.grip * PEDAL_SHARE;
        let x = if self.command.drive_n != 0.0 {
            (self.command.drive_n * DT).clamp(-most, most)
        } else {
            // A brake holds the wheel until its limit, from where on the wheel turns.
            let most = most.min(self.command.brake_ns);
            self.wanted(ALONG, spring, motion).clamp(-most, most)
        };
        self.set(ALONG, x, motion);
        let left = self.left_for_the_side();
        let sliding = motion.along(&self.across).abs();
        let kept = rubber.kept(sliding, motion.along(&self.along).abs());
        let y = self.wanted(ACROSS, spring * left * kept, motion);
        let most = self.grip * left;
        self.set(ACROSS, y.clamp(-most, most), motion);
    }

    /// The share of the grip that the force along the wheel leaves for the side force, so
    /// that both together never exceed the grip.
    fn left_for_the_side(&self) -> f32 {
        if self.command.held || self.grip <= 0.0 {
            return 1.0;
        }
        let used = self.impulse[ALONG] / self.grip;
        (1.0 - used * used).max(0.0).sqrt()
    }

    fn axis(&self, side: usize) -> &Axis {
        if side == ALONG {
            &self.along
        } else {
            &self.across
        }
    }

    /// The impulse along one axis that a spring of `stiffness` (N s per m) gives at the end
    /// of the step, whose speed the impulse itself changes.
    fn wanted(&self, side: usize, stiffness: f32, motion: &Motion) -> f32 {
        let axis = self.axis(side);
        let without = motion.along(axis) - axis.response * self.impulse[side];
        -stiffness * (self.bend[side] + without * DT) / (1.0 + stiffness * DT * axis.response)
    }

    fn set(&mut self, side: usize, impulse: f32, motion: &mut Motion) {
        motion.push(self.axis(side), impulse - self.impulse[side]);
        self.impulse[side] = impulse;
    }

    /// The bend at the end of the step: the one that gives the impulses.
    fn state(&self) -> TyreState {
        if self.grip <= 0.0 {
            return TyreState::default();
        }
        let per_impulse = self.rubber.full_bend / self.grip;
        TyreState {
            bend: [
                -self.impulse[ALONG] * per_impulse,
                -self.impulse[ACROSS] * per_impulse / self.left_for_the_side(),
            ],
        }
    }
}

/// Gives `body` the forces of the tyres for one step. `loads` are the pushes of the ground
/// on the wheels (N s) and `gravity` the speed that gravity adds on average over the step.
pub(super) fn apply(
    body: &mut RigidBody,
    wheels: &[WheelState; WHEEL_COUNT],
    loads: &[f32; WHEEL_COUNT],
    commands: &[WheelCommand; WHEEL_COUNT],
    gravity: Vector,
    params: &CarParams,
    tyres: &mut [TyreState; WHEEL_COUNT],
) {
    let patches = solve(body, wheels, loads, commands, gravity, params, tyres);
    let (mut push, mut turn) = (Vector::ZERO, Vector::ZERO);
    for (patch, tyre) in patches.iter().zip(tyres) {
        let Some(patch) = patch else {
            // In the air it springs back.
            *tyre = TyreState::default();
            continue;
        };
        *tyre = patch.state();
        for side in [ALONG, ACROSS] {
            let axis = patch.axis(side);
            let force = axis.direction * patch.impulse[side];
            push += force;
            turn += axis.arm.cross(force);
        }
    }
    body.apply_impulse(push, false);
    body.apply_torque_impulse(turn, false);
}

/// The impulses of the tyres on the ground, for `apply`.
fn solve(
    body: &RigidBody,
    wheels: &[WheelState; WHEEL_COUNT],
    loads: &[f32; WHEEL_COUNT],
    commands: &[WheelCommand; WHEEL_COUNT],
    gravity: Vector,
    params: &CarParams,
    tyres: &[TyreState; WHEEL_COUNT],
) -> [Option<Patch>; WHEEL_COUNT] {
    let data = &params.own_tyres;
    let mut patches: [Option<Patch>; WHEEL_COUNT] = std::array::from_fn(|i| {
        let (grip, peak_slip) = if is_front(i) {
            (data.front_grip, data.front_peak_slip)
        } else {
            (data.rear_grip, data.rear_peak_slip)
        };
        wheels[i].on_ground.then(|| {
            Patch::new(
                body,
                &wheels[i],
                commands[i],
                grip * loads[i],
                Rubber::new(data, peak_slip),
                params.tyres.roll_influence,
                &tyres[i],
            )
        })
    });
    let mut motion = Motion {
        linear: body.linvel() + gravity,
        angular: body.angvel(),
        inverse_mass: body.mass_properties().local_mprops.inv_mass,
    };
    for _ in 0..ROUNDS {
        for patch in patches.iter_mut().flatten() {
            patch.solve(&mut motion);
        }
    }
    patches
}

#[cfg(test)]
mod tests {
    use rapier3d::prelude::{MassProperties, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle};

    use super::*;
    use crate::vehicle::{WHEEL_RADIUS, connection};

    #[test]
    fn the_slip_curve_peaks_and_falls_to_the_sliding_share() {
        let shipped = CarParams::default().own_tyres;
        for (steepness, slide_share) in [
            (shipped.steepness, shipped.slide_share),
            (1.0, 0.3),
            (10.0, 0.98),
            (3.0, 0.75),
        ] {
            let curve = SlipCurve::new(&OwnTyreParams {
                steepness,
                slide_share,
                ..shipped
            });
            let share = |slip: f32| slip * curve.over_slip(slip);
            assert_eq!(share(0.0), 0.0);
            assert!((share(1.0) - 1.0).abs() < 1e-6);
            assert!((curve.over_slip(0.0) - steepness).abs() < 1e-6);
            assert!((share(1e5) - slide_share).abs() < 1e-3);
            let mut last = 0.0;
            for i in 1..=100 {
                let (up, down) = (share(i as f32 * 0.01), share(1.0 + i as f32 * 0.3));
                assert!(up > last && up <= 1.0 + 1e-6, "{i}: {up} after {last}");
                last = up;
                assert!(down < 1.0 && down > slide_share, "{i}: {down}");
            }
        }
        // As shipped: best at 6 to 8 degrees, a tenth to a quarter less when only sliding.
        for slip in [shipped.front_peak_slip, shipped.rear_peak_slip] {
            assert!((5.0..=8.0).contains(&slip.atan().to_degrees()), "{slip}");
        }
        assert!((0.75..=0.9).contains(&shipped.slide_share));
    }

    /// At a steady slip the bend ends where the force is that of the curve, at any speed,
    /// and has done two thirds of the way after the relaxation length.
    #[test]
    fn the_force_follows_the_curve_after_a_short_distance() {
        let data = CarParams::default().own_tyres;
        let rubber = Rubber::new(&data, 0.12);
        for rolling in [3.0, 10.0, 30.0] {
            for slip in [0.1, 0.5, 1.0, 2.0, 5.0_f32] {
                let sliding = slip * 0.12 * rolling;
                let mut bend = 0.0;
                for _ in 0..200 {
                    bend = (bend + sliding * DT) * rubber.kept(sliding, rolling);
                }
                let share = bend / rubber.full_bend;
                let curve = slip * rubber.curve.over_slip(slip);
                assert!(
                    (share - curve).abs() < 1e-3,
                    "{rolling} {slip}: {share} {curve}"
                );
            }
        }
        let (rolling, sliding) = (1.0, 0.001);
        let steps = (data.relaxation_length_m / (rolling * DT)).round() as usize;
        let run = |steps: usize| {
            (0..steps).fold(0.0, |bend, _| {
                (bend + sliding * DT) * rubber.kept(sliding, rolling)
            })
        };
        let part = run(steps) / run(10_000);
        assert!((0.6..0.68).contains(&part), "{part}");
    }

    /// A car body in the air at the height of a parked one, with its wheels just touching
    /// a level ground.
    fn body(linear: Vector, angular: Vector) -> (PhysicsWorld, RigidBodyHandle) {
        let mass = CarParams::default().mass;
        let inertia = Vector::new(
            mass.inertia_roll_kgm2,
            mass.inertia_yaw_kgm2,
            mass.inertia_pitch_kgm2,
        );
        let centre = Vector::new(0.0, mass.centre_of_mass_height_m, 0.0);
        let mut world = PhysicsWorld::new();
        let builder = RigidBodyBuilder::dynamic()
            .linvel(linear)
            .angvel(angular)
            .additional_mass_properties(MassProperties::new(centre, mass.mass_kg, inertia));
        let body = world.insert_body(builder);
        world.gravity = Vector::ZERO;
        // So that the mass counts, and the body is back where and as fast as it was.
        world.step();
        let moved = &mut world.bodies[body];
        moved.set_position(Default::default(), true);
        moved.set_linvel(linear, true);
        moved.set_angvel(angular, true);
        (world, body)
    }

    fn level_wheels() -> [WheelState; WHEEL_COUNT] {
        std::array::from_fn(|i| {
            let hub = connection(i, WHEEL_RADIUS);
            WheelState {
                on_ground: true,
                mounting: Vector::new(hub.x, 0.5, hub.z),
                contact: Vector::new(hub.x, 0.0, hub.z),
                normal: Vector::Y,
                down: -Vector::Y,
                axle: Vector::Z,
                ..WheelState::default()
            }
        })
    }

    fn energy(body: &RigidBody) -> f32 {
        let mass = CarParams::default().mass;
        let (v, w) = (body.linvel(), body.angvel());
        0.5 * (mass.mass_kg * v.length_squared()
            + mass.inertia_roll_kgm2 * w.x * w.x
            + mass.inertia_yaw_kgm2 * w.y * w.y
            + mass.inertia_pitch_kgm2 * w.z * w.z)
    }

    #[test]
    fn a_tyre_never_exceeds_its_grip_nor_adds_energy() {
        let params = CarParams::default();
        let wheels = level_wheels();
        // One wheel bears nothing, one a lot.
        let loads = [60.0, 100.0, 0.0, 700.0];
        let speeds = [0.0, 0.01, 0.3, 3.0, 40.0];
        let mut commands = Vec::new();
        for held in [false, true] {
            for (drive_n, brake_ns) in [(0.0, 0.0), (0.0, 60.0), (0.0, 2000.0), (3000.0, 4.0)] {
                let command = WheelCommand {
                    steering: 0.0,
                    drive_n: if held { 0.0 } else { drive_n },
                    brake_ns,
                    held,
                };
                commands.push([command; WHEEL_COUNT]);
            }
        }
        for commands in commands {
            for forward in speeds {
                for (sideways, spin) in
                    [(0.0, 0.0), (0.2, 0.0), (5.0, 0.0), (20.0, 0.0), (0.5, 3.0)]
                {
                    let (mut world, handle) = body(
                        Vector::new(forward, 0.0, sideways),
                        Vector::new(0.0, spin, 0.0),
                    );
                    let body = &mut world.bodies[handle];
                    let mut tyres = [TyreState::default(); WHEEL_COUNT];
                    let (none, name) = (Vector::ZERO, format!("{commands:?} {forward} {sideways}"));
                    let patches = solve(body, &wheels, &loads, &commands, none, &params, &tyres);
                    for patch in patches.iter().flatten() {
                        let [x, y] = patch.impulse;
                        let size = (x * x + y * y).sqrt();
                        assert!(size <= patch.grip * 1.0001, "{size} {} {name}", patch.grip);
                        let bend = patch.state().bend;
                        assert!(
                            bend.iter()
                                .all(|b| b.abs() <= patch.rubber.full_bend * 1.0001)
                        );
                    }
                    let before = energy(body);
                    apply(body, &wheels, &loads, &commands, none, &params, &mut tyres);
                    if commands[0].drive_n == 0.0 {
                        let after = energy(body);
                        assert!(after <= before * 1.00001 + 1e-6, "{before} {after} {name}");
                    }
                }
            }
        }
    }

    /// The push of a bump stop is part of the load, so the grip grows with it.
    #[test]
    fn grip_grows_with_the_load() {
        let params = CarParams::default();
        let sideways = |load: f32| {
            let (world, body) = body(Vector::new(20.0, 0.0, 10.0), Vector::ZERO);
            let commands = [WheelCommand::default(); WHEEL_COUNT];
            let tyres = [TyreState::default(); WHEEL_COUNT];
            let patches = solve(
                &world.bodies[body],
                &level_wheels(),
                &[load; WHEEL_COUNT],
                &commands,
                Vector::ZERO,
                &params,
                &tyres,
            );
            patches
                .iter()
                .flatten()
                .map(|p| -p.impulse[ACROSS])
                .sum::<f32>()
        };
        let (light, heavy) = (sideways(20.0), sideways(60.0));
        assert!((heavy / light - 3.0).abs() < 0.1, "{light} {heavy}");
    }
}
