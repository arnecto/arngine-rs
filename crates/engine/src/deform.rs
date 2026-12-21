//! The deformation pipeline of the car body (spec section 3.12), moved out of `car.rs` in
//! step D0 of `docs/PLAN_PANEL_CAGE.md` without any change of behaviour: the undamaged and
//! dented positions of the body's points, the hood's buckle, the fold lines, the bending of
//! the whole body (drawn and collision hulls) and the drawn points. `CarSim` decides when
//! and how hard the car is hit (zones, impulses, collision hulls); this module turns a
//! `Dent` into body shape. No window, GPU or physics library. Car frame: +x forward, +y
//! up, +z right.

use glam::Vec3;

use crate::car_body::{PartKind, Surface};
use crate::crease::Creases;
use crate::damage::{Dent, HoodFold};
use crate::lattice::Lattice;

/// The shape of the car body as it is dented and drawn.
pub(crate) struct Deform {
    /// Undamaged positions of the body's points (`Surface::points`).
    pub(crate) rest: Vec<Vec3>,
    /// The positions as dented, before the hood buckles: what later dents act on, and
    /// what lies under the hood follows.
    pub(crate) dented: Vec<Vec3>,
    pub(crate) hood: HoodFold,
    pub(crate) creases: Creases,
    /// Height of the hood's crease; 0 while it is flat.
    pub(crate) hood_height: f32,
    /// The bending of the whole body, and the drawn body points with it.
    pub(crate) lattice: Lattice,
    /// The drawn points: the body's points with the whole-body bending.
    pub(crate) shown: Vec<Vec3>,
    /// The bend the collision hulls have: it follows `lattice` at `HULL_BEND_SPEED`
    /// (`car.rs`).
    pub(crate) hull_bend: Lattice,
}

impl Deform {
    /// The pipeline of the undamaged `surface` (after its fold lines are cut), with its
    /// fold lines `creases`.
    pub(crate) fn new(surface: &Surface, creases: Creases) -> Self {
        let hood_points: Vec<usize> = (0..)
            .zip(surface.interior_points())
            .filter(|&(_, part)| part == Some(PartKind::Hood))
            .map(|(i, _)| i)
            .collect();
        Self {
            rest: surface.points.clone(),
            dented: surface.points.clone(),
            hood: HoodFold::new(&hood_points, &surface.points),
            creases,
            hood_height: 0.0,
            lattice: Lattice::new(&surface.points),
            shown: surface.points.clone(),
            hull_bend: Lattice::new(&surface.points),
        }
    }

    /// Dents the body by `dent`: the dented points, the followers, then the body's points
    /// with the folds and the hood's buckle on top.
    pub(crate) fn dent_body(&mut self, dent: &Dent, surface: &mut Surface) {
        for (point, &rest) in self.dented.iter_mut().zip(&self.rest) {
            *point = dent.crumple(*point, rest);
        }
        dent.imprint(&mut self.dented);
        // Not dented by themselves: their own wrinkles could carry them through the
        // surface a few millimetres in front of them.
        for follower in &surface.followers {
            let mut moved = Vec3::ZERO;
            for (&anchor, &weight) in follower.anchors.iter().zip(&follower.weights) {
                let anchor = anchor as usize;
                moved += (self.dented[anchor] - self.rest[anchor]) * weight;
            }
            let point = follower.point as usize;
            self.dented[point] = self.rest[point] + moved;
        }
        surface.points.copy_from_slice(&self.dented);
        self.creases
            .fold(&self.dented, &self.rest, &mut surface.points);
        self.hood_height = self.hood.height(&self.dented, &self.rest);
        self.hood.raise(self.hood_height, &mut surface.points);
    }

    /// Bends the drawn points (`shown`) with the whole body from the body's `points`.
    pub(crate) fn show(&mut self, points: &[Vec3]) {
        self.lattice.bend(points, &self.rest, &mut self.shown);
    }
}
