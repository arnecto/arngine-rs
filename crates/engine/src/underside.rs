//! The underside of the car model (spec section 3.12): the nodes `Underbody`, `RunningGear`
//! and `Caliper_*`, all optional. Visual only, like the engine bay, whose meshes and ties
//! to the body it reuses. Unlike the bay it is always drawn. No GPU dependency.

use crate::car_body::Follower;
use crate::engine_bay::BayMesh;
use crate::vehicle::WHEEL_COUNT;

#[derive(Default)]
pub struct Underside {
    /// Arch liners, exhaust and fuel tank, which bend with the body.
    pub soft: BayMesh,
    /// Ties each point of `soft` to the body, as `EngineBay::followers`.
    pub followers: Vec<Follower>,
    /// Subframes, suspension and drive shafts. Rigid, as a crash does not move the wheels.
    pub gear: BayMesh,
    /// Caliper and hub carrier of each wheel, around the wheel's centre. They follow the
    /// wheel but do not turn with it.
    pub calipers: [BayMesh; WHEEL_COUNT],
}
