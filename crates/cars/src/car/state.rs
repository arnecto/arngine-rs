//! The state of the cars as numbers: what `CarSim::state_hash` covers, and the same in parts,
//! so that two runs that should be equal and are not can say where they differ.

use rapier3d::prelude::PhysicsWorld;

use super::Car;
use engine::module::hash::Fnv1a64;

/// A part of a car's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    /// Position, rotation (x, y, z, w), linear and angular velocity.
    Motion,
    /// `Vehicle::wheel_state`: per wheel the suspension length, rolling angle and steering
    /// angle, then the spins, the tyres and the pedals.
    Wheels,
    /// Every point of the body, in the car frame.
    Surface,
    /// The mountings of the wheels and the engine power.
    DriveDamage,
    /// Per detachable part its state, position, rotation and velocities (zeros while
    /// attached).
    Parts,
    /// The displacements of the lattice that bends the drawn body.
    Lattice,
}

impl Component {
    /// In the order of `CarSim::state_hash`, which recorded hashes depend on.
    pub const ALL: [Self; 6] = [
        Self::Motion,
        Self::Wheels,
        Self::Surface,
        Self::DriveDamage,
        Self::Parts,
        Self::Lattice,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Motion => "motion",
            Self::Wheels => "wheels",
            Self::Surface => "surface",
            Self::DriveDamage => "drive damage",
            Self::Parts => "parts",
            Self::Lattice => "lattice",
        }
    }
}

/// The hashes of one car, in the order of `Component::ALL`.
pub type CarHashes = [u64; Component::ALL.len()];

/// The state of all cars after a step, as a hash per car and component.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateHashes {
    pub cars: Vec<CarHashes>,
}

impl StateHashes {
    /// One hash of them all. It is not `CarSim::state_hash`, but as good to compare two
    /// states with, without reading the state a second time.
    pub fn total(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        for hash in self.cars.iter().flatten() {
            hasher.write(&hash.to_le_bytes());
        }
        hasher.finish()
    }

    /// Every car (by index) and component that is not the same in `other`. A car that only
    /// one of them has differs in all.
    pub fn differences(&self, other: &Self) -> Vec<(usize, Component)> {
        let cars = 0..self.cars.len().max(other.cars.len());
        cars.flat_map(|car| {
            Component::ALL
                .into_iter()
                .enumerate()
                .filter(move |&(at, _)| {
                    let hash = |of: &Self| of.cars.get(car).map(|hashes| hashes[at]);
                    hash(self) != hash(other)
                })
                .map(move |(_, component)| (car, component))
        })
        .collect()
    }
}

impl Car {
    /// Writes a part of the car's state to `hasher`: the little-endian bytes of the f32
    /// bits.
    fn hash_component(&self, part: Component, world: &PhysicsWorld, hasher: &mut Fnv1a64) {
        let mut write = |values: &mut dyn Iterator<Item = f32>| {
            for value in values {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        };
        match part {
            Component::Motion => {
                let pose = self.pose(world);
                let (linear, angular) = self.velocity(world);
                write(
                    &mut (pose.position.to_array().into_iter())
                        .chain(pose.rotation.to_array())
                        .chain(linear.to_array())
                        .chain(angular.to_array()),
                );
            }
            Component::Wheels => write(&mut self.vehicle.wheel_state()),
            Component::Surface => {
                write(&mut self.surface.points.iter().flat_map(|p| p.to_array()));
            }
            Component::DriveDamage => write(&mut self.drive.state()),
            Component::Parts => write(&mut self.detachable.state(world)),
            Component::Lattice => write(&mut self.lattice.state()),
        }
    }

    /// Writes the whole state of the car to `hasher` (FNV-1a 64-bit, `CarSim::state_hash`):
    /// its components one after the other.
    pub(super) fn hash_state(&self, world: &PhysicsWorld, hasher: &mut Fnv1a64) {
        for part in Component::ALL {
            self.hash_component(part, world, hasher);
        }
    }

    /// The hash of each component.
    pub(super) fn component_hashes(&self, world: &PhysicsWorld) -> CarHashes {
        Component::ALL.map(|part| {
            let mut hasher = Fnv1a64::new();
            self.hash_component(part, world, &mut hasher);
            hasher.finish()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::{CarSim, scripted_input};
    use glam::Vec3;

    #[test]
    fn each_component_shows_its_own_change() {
        let mut sim = CarSim::with_start_velocity(Vec3::NEG_X * 15.0);
        let start = sim.component_hashes();
        assert_eq!(start.cars.len(), 1);
        assert_eq!(start.differences(&start), []);
        let changed = |sim: &CarSim| -> Vec<Component> {
            let differences = start.differences(&sim.component_hashes());
            differences.into_iter().map(|(_, part)| part).collect()
        };
        for tick in 0..30 {
            sim.step(scripted_input(tick));
        }
        // It rolls towards the wall.
        assert_eq!(changed(&sim), [Component::Motion, Component::Wheels]);
        for tick in 30..400 {
            sim.step(scripted_input(tick));
        }
        assert!(changed(&sim).contains(&Component::Surface));
        assert_ne!(start.total(), sim.component_hashes().total());

        let one = |change: &dyn Fn(&mut Car)| {
            let mut other = CarSim::with_start_velocity(Vec3::NEG_X * 15.0);
            change(&mut other.system.cars[0]);
            changed(&other)
        };
        assert_eq!(one(&|_| ()), []);
        assert_eq!(
            one(&|car| car.surface.points[7].y += 0.001),
            [Component::Surface]
        );
        assert_eq!(one(&|car| car.drive.power = 0.5), [Component::DriveDamage]);
    }

    #[test]
    fn a_car_that_only_one_has_differs_in_all() {
        let one = StateHashes { cars: vec![[1; 6]] };
        let two = StateHashes {
            cars: vec![[1; 6], [2; 6]],
        };
        assert_eq!(one.differences(&two), Component::ALL.map(|part| (1, part)));
        assert_ne!(one.total(), two.total());
    }
}
