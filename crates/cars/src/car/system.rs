//! The cars as a simulation system of the engine's world (`world::System`).
//!
//! The step runs in phases, each over the cars in their order. Before the physics step: A,
//! per car, the input, the wheels, the air and the velocities before the step. After it: B,
//! per car, the hinges of its parts and its contacts, with the static boxes and the other
//! cars, and its crushing against the boxes; C, per pair of cars in the order of their
//! indices, what they do to each other (`pair::crash`); D, per car, the end of a hit, the
//! collision shapes, the damage systems, the bend of the parts, the paint, the impacts and
//! the sparks; last the debris. With one car this is exactly the order of the single-car
//! step, which the hash depends on.

use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use rapier3d::prelude::{ColliderHandle, PhysicsHooks};

use super::{Car, MAX_CARS, MAX_OBSTACLES, Other, SimEvent, jam, pair};
use crate::debris::Debris;
use crate::vehicle::CarInput;
use engine::module::base::Pose;
use engine::module::hash::Fnv1a64;
use engine::module::time::DT;
use engine::module::world::{Events, Prop, System, World};

/// The cars of a scene and what they share.
pub(super) struct CarSystem {
    /// In the order their bodies were added to the world; never empty.
    pub(super) cars: Vec<Car>,
    /// The loose pieces of all cars. Looks only: not part of the hash.
    pub(super) debris: Debris,
    /// The collision parts of all cars (collider, car, part), to tell whose a contact's
    /// other collider is. Rebuilt whenever the cars change.
    pub(super) hulls: Vec<(ColliderHandle, usize, usize)>,
    /// The cars that are jammed on an obstacle, found anew in every step; kept to reuse
    /// the allocation.
    pub(super) jams: Vec<jam::Jam>,
    /// For the coming step: what the driver of each car holds, by index into `cars`. A car
    /// that nobody drives has none.
    pub(super) inputs: [Option<CarInput>; MAX_CARS],
    /// Wall-clock time of phases B and C of the last step. Measured only.
    pub(super) crush_time: Duration,
    /// What happened to all cars in the last step, car by car.
    pub(super) events: Events<SimEvent>,
}

impl CarSystem {
    pub(super) fn new(cars: Vec<Car>, debris: Debris) -> Self {
        let mut system = Self {
            cars,
            debris,
            hulls: Vec::new(),
            jams: Vec::new(),
            inputs: [None; MAX_CARS],
            crush_time: Duration::ZERO,
            events: Events::with_capacity(32),
        };
        system.rebuild_hulls();
        system
    }

    /// Fills `hulls` from the cars.
    fn rebuild_hulls(&mut self) {
        self.hulls.clear();
        for (index, car) in self.cars.iter().enumerate() {
            for (part, hull) in car.parts.iter().enumerate() {
                self.hulls.push((hull.collider, index, part));
            }
        }
    }

    /// Brings what depends on the list of cars up to date.
    pub(super) fn cars_changed(&mut self) {
        for (index, car) in self.cars.iter_mut().enumerate() {
            car.index = index;
            // What they touched may be a car that is gone, or has moved.
            car.contacts.retain(|c| matches!(c.other, Other::Box(_)));
            car.quiet_cars = [u8::MAX; MAX_CARS];
        }
        self.rebuild_hulls();
    }

    /// Every car counts every static box as untouched for long (their order changed).
    pub(super) fn forget_box_contacts(&mut self) {
        for car in &mut self.cars {
            car.quiet = [u8::MAX; 1 + MAX_OBSTACLES];
        }
    }

    fn move_debris(&mut self, props: &[Prop]) {
        let nowhere = Pose {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        };
        let mut boxes = [(nowhere, Vec3::ZERO); MAX_OBSTACLES];
        // The ground is not among them: the debris has its own.
        let obstacles = &props[1..];
        let count = obstacles.len().min(MAX_OBSTACLES);
        for (slot, prop) in boxes.iter_mut().zip(obstacles) {
            *slot = (prop.pose(), prop.half_extents());
        }
        self.debris.step(DT, &boxes[..count]);
    }
}

impl System for CarSystem {
    /// Phase A.
    fn before_step(&mut self, world: &mut World) {
        self.events.clear();
        let physics = &mut world.physics;
        for (index, car) in self.cars.iter_mut().enumerate() {
            let driven = self.inputs.get(index).copied().flatten();
            let input = driven.unwrap_or_else(|| car.coast_input(physics));
            car.begin_step(physics, input);
        }
        pair::look_ahead(&self.cars, physics);
        jam::find(&mut self.jams, world, &self.cars);
    }

    fn contact_hooks(&self) -> &dyn PhysicsHooks {
        self
    }

    /// Phases B, C and D and the debris.
    fn after_step(&mut self, world: &mut World) {
        let crush_start = Instant::now();
        let (physics, props) = world.lend();
        for car in &mut self.cars {
            car.crush_on_boxes(physics, props, &self.hulls, &mut self.debris);
        }
        for second in 1..self.cars.len() {
            let (before, rest) = self.cars.split_at_mut(second);
            for first in before {
                pair::crash(first, &mut rest[0], physics, &mut self.debris);
            }
        }
        self.crush_time = crush_start.elapsed();
        for car in &mut self.cars {
            car.finish_step(physics, props, &mut self.debris);
        }
        for car in &self.cars {
            self.events.extend(&car.step_events);
        }
        for car in &mut self.cars {
            let pose = car.pose(physics);
            car.vehicle.measure_shown(pose, physics);
        }
        self.move_debris(props);
    }

    /// Car by car (`Car::hash_state`).
    fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
        for car in &self.cars {
            car.hash_state(&world.physics, hasher);
        }
    }
}
