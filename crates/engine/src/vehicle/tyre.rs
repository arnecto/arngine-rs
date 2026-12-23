//! The tyres of the engine's own wheel model (spec section 3.12, "Own tyre model").
//!
//! Between the wheel and the ground sits a patch of rubber that bends: it is dragged along
//! by the sliding of the tyre over the ground and straightens as the wheel rolls on and
//! puts fresh rubber down. Its bend (m) is the only state, and the force is a spring's, so
//! that one rule covers everything: a rolling tyre gets the force of the slip curve after a
//! short distance (the relaxation length), a locked one the sliding force against the way
//! it slides, and a parked one is held by its bent rubber without creeping.
//!
//! What slides over the ground is the surface of the tyre, so the spin of the wheel counts:
//! engine and brake turn the wheel, and only the slip that comes of it moves the car. A
//! brake is dry friction: it takes off spin up to its limit and then holds the wheel.
//!
//! The force of a step is worked out from the speeds at the end of that step, those of the
//! car and of the wheel, which it changes itself (an implicit step), and the four wheels,
//! which hold one body, are solved together. So a tyre never does more than stop its own
//! slip, however stiff it is and however light the wheel.
//!
//! Only `+ - * /` and square roots, in a fixed order.

use rapier3d::prelude::{RigidBody, Vector};

use super::{WHEEL_COUNT, WheelState, is_front};
use crate::car_params::{CarParams, OwnTyreParams};
use crate::sim::DT;

/// Rounds over the wheels. The rubber gives way, so few are needed.
const ROUNDS: usize = 10;
/// A tyre that hardly rolls keeps its best grip until it slides at about this speed (m/s),
/// times the peak slip.
const LETTING_GO: f32 = 2.0;

/// The rubber of a wheel that stands still is this much stiffer than the relaxation length
/// says, which also stands for the slip of a rolling tyre. Without that a car would swing
/// back further after a stop.
const STANDING: f32 = 3.0;
/// It also resists the speed at which it bends, as if it were bent by this much time (s)
/// more of it, so that the car does not swing on.
const DAMPING: f32 = 0.07;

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

impl TyreState {
    /// For the state hash.
    pub(super) fn values(&self) -> [f32; 2] {
        self.bend
    }
}

/// What turns a wheel in a step, as impulses at the surface of its tyre (N s).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Torques {
    /// Of the engine, positive forwards.
    pub(super) drive: f32,
    /// The most that the brakes take.
    pub(super) brake: f32,
}

/// The wheels as things that turn. Speeds are those of the surface of the tyre against the
/// axle (m/s), positive forwards.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spinning {
    pub(super) speeds: [f32; WHEEL_COUNT],
    /// Inertia over the square of the radius: what the surface of the tyre seems to weigh
    /// (kg).
    pub(super) mass: f32,
    pub(super) torques: [Torques; WHEEL_COUNT],
    /// The most that the differential passes from the faster rear wheel to the slower one
    /// (N s at the surface of the tyres).
    pub(super) differential: f32,
}

/// One of the wheels of `Spinning`.
struct Turning {
    speed: f32,
    mass: f32,
    torques: Torques,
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

    /// The share of the grip that a tyre has left which stands still and slides at `sliding`.
    fn standing_share(&self, sliding: f32) -> f32 {
        let slip = 1.0 + sliding / (LETTING_GO * self.peak_slip);
        slip * self.curve.over_slip(slip)
    }
}

/// One wheel and its tyre during the solving. In the air it has no grip.
struct Patch {
    rubber: Rubber,
    along: Axis,
    across: Axis,
    /// The most that the tyre can push (N s).
    grip: f32,
    /// Given impulses, forwards and to the right (N s).
    impulse: [f32; 2],
    /// Before the step and after it.
    bend: [f32; 2],
    new_bend: [f32; 2],
    /// The grip that the tyre has as it slides at the end of the step (N s).
    most: f32,
    /// `Spinning::mass`.
    mass: f32,
    /// Surface speed of the wheel at the end of the step without tyre and brake.
    free: f32,
    /// The most that the brake takes (N s).
    brake: f32,
    /// Surface speed at the end of the step, and what a unit impulse on the wheel adds to
    /// it.
    surface: f32,
    give: f32,
}

impl Patch {
    fn new(
        body: &RigidBody,
        wheel: &WheelState,
        grip: f32,
        rubber: Rubber,
        roll_influence: f32,
        state: &TyreState,
        turning: Turning,
    ) -> Self {
        let Turning {
            speed,
            mass,
            torques,
        } = turning;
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
            new_bend: [0.0; 2],
            most: grip,
            mass,
            free: speed + torques.drive / mass,
            brake: torques.brake,
            surface: speed,
            give: 1.0 / mass,
        }
    }

    /// One round: sets both impulses and the spin to what fits the present speeds of the
    /// body.
    fn solve(&mut self, motion: &mut Motion) {
        let along = motion.along(&self.along) - self.surface;
        let across = motion.along(&self.across);
        let sliding = (along * along + across * across).sqrt();
        let kept = self.rubber.kept(sliding, self.surface.abs());
        // Of the rubber (N s per m).
        let spring = self.grip / self.rubber.full_bend * kept;
        let standing_grip = self.grip * self.rubber.standing_share(sliding);
        let (x, stands) = self.wanted_along(spring, standing_grip, motion);
        let y_free = self.without(ACROSS, motion);
        let (y, most) = if stands {
            (self.standing_pull(ACROSS, spring, y_free), standing_grip)
        } else {
            let step = spring * DT;
            let y = -spring * (self.bend[ACROSS] + y_free * DT);
            (y / (1.0 + step * self.across.response), self.grip)
        };
        self.most = most;
        // One limit for both directions together.
        let size = (x * x + y * y).sqrt();
        let share = if size > most { most / size } else { 1.0 };
        for (side, impulse) in [(ALONG, x), (ACROSS, y)] {
            // The bend that goes with it, without what the damping adds.
            let mut speed = self.without(side, motion) + self.axis(side).response * impulse;
            if stands {
                speed *= STANDING;
            } else if side == ALONG {
                speed -= self.turning(x);
            }
            self.new_bend[side] = (self.bend[side] + speed * DT) * kept;
            self.set(side, impulse * share, motion);
        }
        self.surface = self.turning(self.impulse[ALONG]);
    }

    /// Surface speed of the wheel at the end of the step when the tyre gives the car
    /// `impulse` along the wheel. The brake holds the wheel if it can, or else is against
    /// its spin with all it has.
    fn turning(&self, impulse: f32) -> f32 {
        let turned = self.mass * self.free - impulse;
        (turned - turned.clamp(-self.brake, self.brake)) / self.mass
    }

    /// Speed of the car over the ground along an axis at the end of the step without the
    /// impulse of this tyre.
    fn without(&self, side: usize, motion: &Motion) -> f32 {
        let axis = self.axis(side);
        motion.along(axis) - axis.response * self.impulse[side]
    }

    /// The impulse along an axis from the rubber of a wheel that stands still, with the car
    /// at `speed` without it.
    fn standing_pull(&self, side: usize, stiffness: f32, speed: f32) -> f32 {
        let time = STANDING * (DT + DAMPING);
        let response = self.axis(side).response;
        -stiffness * (self.bend[side] + speed * time) / (1.0 + stiffness * time * response)
    }

    /// The impulse along the wheel for a spring of `stiffness`, and whether the wheel stands
    /// still at the end of the step, where its tyre has `standing_grip`.
    fn wanted_along(&mut self, stiffness: f32, standing_grip: f32, motion: &Motion) -> (f32, bool) {
        let speed = self.without(ALONG, motion);
        let standing = self.standing_pull(ALONG, stiffness, speed);
        if self.turning(standing.clamp(-standing_grip, standing_grip)) == 0.0 {
            self.give = 0.0;
            return (standing, true);
        }
        // It turns, with all of the brake against it.
        let needed = self.mass * self.free - standing;
        let free = self.free - needed.clamp(-self.brake, self.brake) / self.mass;
        let step = stiffness * DT;
        let held = 1.0 + step * self.along.response;
        let all = held + step / self.mass;
        self.give = held / (all * self.mass);
        (
            -stiffness * (self.bend[ALONG] + (speed - free) * DT) / all,
            false,
        )
    }

    fn axis(&self, side: usize) -> &Axis {
        if side == ALONG {
            &self.along
        } else {
            &self.across
        }
    }

    fn set(&mut self, side: usize, impulse: f32, motion: &mut Motion) {
        motion.push(self.axis(side), impulse - self.impulse[side]);
        self.impulse[side] = impulse;
    }

    /// The bend at the end of the step, no more than the grip can hold. In the air the
    /// rubber springs back.
    fn state(&self) -> TyreState {
        if self.grip <= 0.0 {
            return TyreState::default();
        }
        let [x, y] = self.new_bend;
        let size = (x * x + y * y).sqrt();
        let most = self.rubber.full_bend * (self.most / self.grip);
        let share = if size > most { most / size } else { 1.0 };
        TyreState {
            bend: [x * share, y * share],
        }
    }
}

/// Gives `body` the forces of the tyres for one step and `spinning` the new speeds. `loads`
/// are the pushes of the ground on the wheels (N s) and `gravity` the speed that gravity
/// adds on average over the step.
pub(super) fn apply(
    body: &mut RigidBody,
    wheels: &[WheelState; WHEEL_COUNT],
    loads: &[f32; WHEEL_COUNT],
    gravity: Vector,
    params: &CarParams,
    tyres: &mut [TyreState; WHEEL_COUNT],
    spinning: &mut Spinning,
) {
    let patches = solve(body, wheels, loads, gravity, params, tyres, spinning);
    let (mut push, mut turn) = (Vector::ZERO, Vector::ZERO);
    for (index, patch) in patches.iter().enumerate() {
        // In the air it springs back.
        tyres[index] = patch.state();
        spinning.speeds[index] = patch.surface;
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

/// The impulses of the tyres on the ground and the spin of the wheels, for `apply`.
fn solve(
    body: &RigidBody,
    wheels: &[WheelState; WHEEL_COUNT],
    loads: &[f32; WHEEL_COUNT],
    gravity: Vector,
    params: &CarParams,
    tyres: &[TyreState; WHEEL_COUNT],
    spinning: &Spinning,
) -> [Patch; WHEEL_COUNT] {
    let data = &params.own_tyres;
    let mut patches: [Patch; WHEEL_COUNT] = std::array::from_fn(|i| {
        let (grip, peak_slip) = if is_front(i) {
            (data.front_grip, data.front_peak_slip)
        } else {
            (data.rear_grip, data.rear_peak_slip)
        };
        let load = if wheels[i].on_ground { loads[i] } else { 0.0 };
        Patch::new(
            body,
            &wheels[i],
            grip * load,
            Rubber::new(data, peak_slip),
            params.tyres.roll_influence,
            &tyres[i],
            Turning {
                speed: spinning.speeds[i],
                mass: spinning.mass,
                torques: spinning.torques[i],
            },
        )
    });
    let mut motion = Motion {
        linear: body.linvel() + gravity,
        angular: body.angvel(),
        inverse_mass: body.mass_properties().local_mprops.inv_mass,
    };
    let mut passed = 0.0;
    for _ in 0..ROUNDS {
        for patch in &mut patches {
            patch.solve(&mut motion);
        }
        let [.., left, right] = &mut patches;
        let give = left.give + right.give;
        if spinning.differential > 0.0 && give > 0.0 {
            let most = spinning.differential;
            let sum = (passed + (left.surface - right.surface) / give).clamp(-most, most);
            left.free -= (sum - passed) / left.mass;
            right.free += (sum - passed) / right.mass;
            passed = sum;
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
        // As shipped: best at 5 to 9 degrees, a tenth to a quarter less when only sliding.
        for slip in [shipped.front_peak_slip, shipped.rear_peak_slip] {
            assert!((5.0..=9.0).contains(&slip.atan().to_degrees()), "{slip}");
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

    /// Of the car and its turning wheels.
    fn energy(body: &RigidBody, spinning: &Spinning) -> f32 {
        let mass = CarParams::default().mass;
        let (v, w) = (body.linvel(), body.angvel());
        let wheels = spinning.speeds.map(|speed| spinning.mass * speed * speed);
        0.5 * (wheels.iter().sum::<f32>()
            + mass.mass_kg * v.length_squared()
            + mass.inertia_roll_kgm2 * w.x * w.x
            + mass.inertia_yaw_kgm2 * w.y * w.y
            + mass.inertia_pitch_kgm2 * w.z * w.z)
    }

    /// The mass of the wheels at the surface of their tyres.
    fn mass() -> f32 {
        CarParams::default().own_wheels.inertia_kgm2 / (WHEEL_RADIUS * WHEEL_RADIUS)
    }

    /// All wheels rolling at `speed` with the same torques, and an open differential.
    fn spinning(speed: f32, torques: Torques) -> Spinning {
        Spinning {
            speeds: [speed; WHEEL_COUNT],
            mass: mass(),
            torques: [torques; WHEEL_COUNT],
            differential: 0.0,
        }
    }

    #[test]
    fn a_tyre_never_exceeds_its_grip_nor_adds_energy() {
        let params = CarParams::default();
        let wheels = level_wheels();
        // One wheel bears nothing, one a lot.
        let loads = [60.0, 100.0, 0.0, 700.0];
        let speeds = [0.0, 0.01, 0.3, 3.0, 40.0];
        for (drive, brake) in [
            (0.0, 0.0),
            (0.0, 60.0),
            (0.0, 2000.0),
            (50.0, 4.0),
            (50.0, 60.0),
        ] {
            for forward in speeds {
                for (sideways, spin) in
                    [(0.0, 0.0), (0.2, 0.0), (5.0, 0.0), (20.0, 0.0), (0.5, 3.0)]
                {
                    for surface in [0.0, forward, 2.0 * forward] {
                        let (mut world, handle) = body(
                            Vector::new(forward, 0.0, sideways),
                            Vector::new(0.0, spin, 0.0),
                        );
                        let body = &mut world.bodies[handle];
                        let mut turning = spinning(surface, Torques { drive, brake });
                        let mut tyres = [TyreState::default(); WHEEL_COUNT];
                        let none = Vector::ZERO;
                        let name = format!("{drive} {brake} {forward} {sideways} {surface}");
                        let before = energy(body, &turning);
                        for _ in 0..3 {
                            let patches =
                                solve(body, &wheels, &loads, none, &params, &tyres, &turning);
                            for patch in &patches {
                                let [x, y] = patch.impulse;
                                let size = (x * x + y * y).sqrt();
                                assert!(size <= patch.grip * 1.0001, "{size} {name}");
                                let [x, y] = patch.state().bend;
                                let bend = (x * x + y * y).sqrt();
                                let most = patch.rubber.full_bend * 1.0001;
                                assert!(bend <= most, "{bend} {most} {name}");
                            }
                            apply(
                                body,
                                &wheels,
                                &loads,
                                none,
                                &params,
                                &mut tyres,
                                &mut turning,
                            );
                            if drive == 0.0 {
                                let after = energy(body, &turning);
                                assert!(
                                    after <= before * 1.00001 + 1e-6,
                                    "{before} {after} {name}"
                                );
                            }
                        }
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
            let patches = solve(
                &world.bodies[body],
                &level_wheels(),
                &[load; WHEEL_COUNT],
                Vector::ZERO,
                &params,
                &[TyreState::default(); WHEEL_COUNT],
                &spinning(20.0, Torques::default()),
            );
            patches.iter().map(|p| -p.impulse[ACROSS]).sum::<f32>()
        };
        let (light, heavy) = (sideways(20.0), sideways(60.0));
        assert!((heavy / light - 3.0).abs() < 0.1, "{light} {heavy}");
    }

    /// The body stays at `speed` for `steps`, with `torques` at the rear wheels only. Gives
    /// the wheels and the last forwards impulses.
    fn held_at(
        speed: f32,
        rear_loads: [f32; 2],
        torques: Torques,
        differential: f32,
        steps: usize,
    ) -> (Spinning, [f32; WHEEL_COUNT]) {
        let params = CarParams::default();
        let loads = [60.0, 60.0, rear_loads[0], rear_loads[1]];
        let mut turning = spinning(speed, Torques::default());
        turning.torques[2] = torques;
        turning.torques[3] = torques;
        turning.differential = differential;
        let mut tyres = [TyreState::default(); WHEEL_COUNT];
        let mut impulses = [0.0; WHEEL_COUNT];
        for _ in 0..steps {
            let (mut world, handle) = body(Vector::new(speed, 0.0, 0.0), Vector::ZERO);
            let body = &mut world.bodies[handle];
            let wheels = level_wheels();
            let none = Vector::ZERO;
            let patches = solve(body, &wheels, &loads, none, &params, &tyres, &turning);
            impulses = patches.each_ref().map(|patch| patch.impulse[ALONG]);
            apply(
                body,
                &wheels,
                &loads,
                none,
                &params,
                &mut tyres,
                &mut turning,
            );
        }
        (turning, impulses)
    }

    #[test]
    fn a_driven_wheel_spins_only_where_it_has_too_little_load() {
        let params = CarParams::default();
        let grip = params.own_tyres.rear_grip;
        let drive = Torques {
            drive: 50.0,
            brake: 0.0,
        };
        let (wheels, impulses) = held_at(10.0, [60.0, 10.0], drive, 0.0, 30);
        // The loaded one takes the drive up with a little slip.
        assert!((0.05..1.0).contains(&(wheels.speeds[2] - 10.0)));
        assert!((impulses[2] - 50.0).abs() < 1.0, "{impulses:?}");
        // The other one runs away, and slides with what is left of its grip.
        assert!(wheels.speeds[3] > 40.0, "{:?}", wheels.speeds);
        let share = impulses[3] / (grip * 10.0);
        let slide = params.own_tyres.slide_share;
        assert!((slide - 0.01..0.9).contains(&share), "{share}");
        // In the air it only turns up.
        let (wheels, impulses) = held_at(10.0, [60.0, 0.0], drive, 0.0, 6);
        let free = 10.0 + 6.0 * 50.0 / mass();
        assert!(
            (wheels.speeds[3] - free).abs() < 0.01,
            "{:?}",
            wheels.speeds
        );
        assert_eq!(impulses[3], 0.0);
    }

    #[test]
    fn the_differential_passes_no_more_than_its_limit() {
        let drive = Torques {
            drive: 50.0,
            brake: 0.0,
        };
        let run = |differential| held_at(10.0, [100.0, 0.0], drive, differential, 60);
        let (open, impulses) = run(0.0);
        assert!(open.speeds[3] > 100.0 && (impulses[2] - 50.0).abs() < 1.0);
        // With some friction the wheel on the ground gets that much more.
        let (_, impulses) = run(20.0);
        assert!((impulses[2] - 70.0).abs() < 1.0, "{impulses:?}");
        // With a lot of it both wheels turn alike and one drives with all there is.
        let (locked, impulses) = run(2000.0);
        assert!((locked.speeds[2] - locked.speeds[3]).abs() < 0.05);
        assert!((impulses[2] - 100.0).abs() < 2.0, "{impulses:?}");
    }

    #[test]
    fn a_brake_locks_the_wheel_if_it_is_stronger_than_the_grip() {
        let grip = CarParams::default().own_tyres.rear_grip * 60.0;
        let brake = |brake: f32| held_at(20.0, [60.0; 2], Torques { drive: 0.0, brake }, 0.0, 60);
        let (wheels, impulses) = brake(0.8 * grip);
        assert!(wheels.speeds[2] > 18.0, "{:?}", wheels.speeds);
        assert!((impulses[2] + 0.8 * grip).abs() < 0.5, "{impulses:?}");
        let (wheels, impulses) = brake(1.2 * grip);
        assert_eq!(wheels.speeds[2], 0.0);
        // Then it slides, with less grip than before.
        let share = -impulses[2] / grip;
        assert!((0.80..0.86).contains(&share), "{share}");
    }
}
