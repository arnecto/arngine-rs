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
    /// The dented positions for the drawing: like `dented`, dented by `Dent::crumple_drawn`
    /// and `Dent::imprint_drawn`. Only the drawing uses them; the collision hulls, the
    /// parts' strain and everything else of the physics read `dented` and the body's points.
    pub(crate) drawn: Vec<Vec3>,
    /// The move of each point of `drawn` that draws the sheet in towards an obstacle
    /// (`Dent::draw_in`).
    pub(crate) drawn_in: Vec<Vec3>,
    /// The body's points as drawn: `drawn` drawn in, with the followers and with the folds
    /// and the hood's buckle of the body's points, before the whole-body bending.
    pub(crate) visible: Vec<Vec3>,
    /// The drawn points: `visible` with the whole-body bending.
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
            drawn: surface.points.clone(),
            drawn_in: vec![Vec3::ZERO; surface.points.len()],
            visible: surface.points.clone(),
            shown: surface.points.clone(),
            hull_bend: Lattice::new(&surface.points),
        }
    }

    /// Dents the body by `dent`: the dented points, the followers, then the body's points
    /// with the folds and the hood's buckle on top.
    pub(crate) fn dent_body(&mut self, dent: &Dent, surface: &mut Surface) {
        // The body's points and the drawing's copy share the wrinkles of the crumple.
        for ((point, drawn), &rest) in self.dented.iter_mut().zip(&mut self.drawn).zip(&self.rest) {
            (*point, *drawn) = dent.crumple_both(*point, *drawn, rest);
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
        self.dent_drawn(dent, surface);
    }

    /// The rest of the dent on the drawing's copy, after its crumple (`dent_body`): the
    /// imprint, the draw-in towards the obstacle, the followers, and the folds and the
    /// hood's buckle of the body's points.
    pub(crate) fn dent_drawn(&mut self, dent: &Dent, surface: &Surface) {
        dent.imprint_drawn(&mut self.drawn);
        dent.draw_in(&self.drawn, &self.rest, &mut self.drawn_in);
        for ((out, &drawn), &by) in self.visible.iter_mut().zip(&self.drawn).zip(&self.drawn_in) {
            *out = drawn + by;
        }
        for follower in &surface.followers {
            let mut moved = Vec3::ZERO;
            for (&anchor, &weight) in follower.anchors.iter().zip(&follower.weights) {
                let anchor = anchor as usize;
                moved += (self.visible[anchor] - self.rest[anchor]) * weight;
            }
            let point = follower.point as usize;
            self.visible[point] = self.rest[point] + moved;
        }
        // The folds and the hood's buckle as the body's points have them: their state
        // stays with the plain dent, which the physics reads.
        for ((out, &folded), &dented) in self
            .visible
            .iter_mut()
            .zip(&surface.points)
            .zip(&self.dented)
        {
            *out += folded - dented;
        }
    }

    /// Bends the drawn points (`shown`) with the whole body from `visible`.
    pub(crate) fn show(&mut self) {
        self.lattice
            .bend(&self.visible, &self.rest, &mut self.shown);
    }
}
