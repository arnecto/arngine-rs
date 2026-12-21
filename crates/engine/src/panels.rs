//! Body panels (step D1 of `docs/PLAN_PANEL_CAGE.md`, spec section 3.12): every visible
//! face of the car body belongs to one sheet-metal panel. The detachable parts and the
//! front fenders are panels by their node in the model; the rest of the body (the `Body`
//! node) is split into panels by bands of x and height taken from the key columns and level
//! lines of `assets/models/make_sedan.py`. The models are not changed: points stay welded,
//! and a point used by faces of two panels belongs to the panel of the higher rank.
//!
//! There is no registry of car types yet (`car_type.rs` of the multi-car plan), so the
//! bands of the one loaded model, the sedan, live here. Car frame: +x forward, +y up,
//! +z right.

use glam::Vec3;

use crate::car_body::{PartKind, along};
use crate::damage::{CORE_MAX, CORE_MIN};

/// A sheet-metal panel of the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Panel {
    /// The body ahead of the windscreen and below the window base: the front face above
    /// the bumper, the strip ahead of the hood and the inner wings.
    FrontEnd,
    /// The body behind the rear wheel arches' rear posts.
    RearEnd,
    Roof,
    /// Pillars, sill and rear quarter of one side, one stamping in a real car.
    BodySideL,
    BodySideR,
    Floor,
    FenderFL,
    FenderFR,
    BumperF,
    BumperR,
    Hood,
    DoorL,
    DoorR,
    DoorRL,
    DoorRR,
    Trunk,
}

/// The number of panels.
pub const PANEL_COUNT: usize = 16;

impl Panel {
    /// All panels, in the order of their index (`panel as usize`).
    pub const ALL: [Self; PANEL_COUNT] = [
        Self::FrontEnd,
        Self::RearEnd,
        Self::Roof,
        Self::BodySideL,
        Self::BodySideR,
        Self::Floor,
        Self::FenderFL,
        Self::FenderFR,
        Self::BumperF,
        Self::BumperR,
        Self::Hood,
        Self::DoorL,
        Self::DoorR,
        Self::DoorRL,
        Self::DoorRR,
        Self::Trunk,
    ];

    /// Which panel keeps a point that faces of two panels share: the structure (body
    /// sides, roof, ends, floor) before the fenders, and those before the doors, lids and
    /// bumpers. Within a rank the panel that comes first in `ALL` keeps it.
    pub fn rank(self) -> u8 {
        match self {
            Self::FrontEnd
            | Self::RearEnd
            | Self::Roof
            | Self::BodySideL
            | Self::BodySideR
            | Self::Floor => 3,
            Self::FenderFL | Self::FenderFR => 2,
            Self::BumperF
            | Self::BumperR
            | Self::Hood
            | Self::DoorL
            | Self::DoorR
            | Self::DoorRL
            | Self::DoorRR
            | Self::Trunk => 1,
        }
    }

    /// Whether `self` keeps a point that it shares with `other`.
    pub fn outranks(self, other: Self) -> bool {
        (self.rank(), other as u8) > (other.rank(), self as u8)
    }

    /// The panels of the front crumple zone, whose sheet keeps its edge lengths (D1).
    pub fn is_front(self) -> bool {
        matches!(
            self,
            Self::FrontEnd | Self::BumperF | Self::Hood | Self::FenderFL | Self::FenderFR
        )
    }

    /// The panel of a detachable part.
    pub fn of_part(kind: PartKind) -> Self {
        match kind {
            PartKind::FrontBumper => Self::BumperF,
            PartKind::RearBumper => Self::BumperR,
            PartKind::Hood => Self::Hood,
            PartKind::LeftDoor => Self::DoorL,
            PartKind::RightDoor => Self::DoorR,
            PartKind::LeftRearDoor => Self::DoorRL,
            PartKind::RightRearDoor => Self::DoorRR,
            PartKind::Trunk => Self::Trunk,
        }
    }
}

/// How high the model's ground is below the car frame's origin (m): `make_sedan.py` gives
/// heights above the ground, the car frame has its origin `GROUND` above it.
const GROUND: f32 = 0.845;
/// The level lines of `make_sedan.py` (x, height above the ground), straight between the
/// points (the script's curves are smooth through the same points; a band needs no more):
/// 1 floor edge, 5 window base (the hood's edge at the front), 6 roof rail.
const H1: [(f32, f32); 7] = [
    (-2.22, 0.31),
    (-2.1, 0.27),
    (-1.9, 0.23),
    (0.0, 0.20),
    (1.9, 0.21),
    (2.12, 0.215),
    (2.22, 0.23),
];
const H5: [(f32, f32); 15] = [
    (-2.22, 0.855),
    (-2.1, 0.875),
    (-1.9, 0.97),
    (-1.7, 1.045),
    (-1.3, 1.07),
    (-1.0, 1.06),
    (-0.2, 1.025),
    (0.5, 1.0),
    (1.0, 0.985),
    (1.41, 0.93),
    (1.6, 0.885),
    (1.85, 0.775),
    (2.0, 0.69),
    (2.12, 0.635),
    (2.22, 0.62),
];
const H6: [(f32, f32); 16] = [
    (-2.22, 1.025),
    (-2.15, 1.055),
    (-1.83, 1.10),
    (-1.55, 1.155),
    (-1.24, 1.265),
    (-1.0, 1.355),
    (-0.65, 1.415),
    (-0.2, 1.425),
    (0.25, 1.37),
    (0.62, 1.215),
    (1.0, 1.035),
    (1.41, 0.965),
    (1.79, 0.875),
    (2.0, 0.815),
    (2.12, 0.775),
    (2.22, 0.755),
];
/// Half width of the roof rail (`W6`).
const W6: [(f32, f32); 12] = [
    (-2.22, 0.545),
    (-2.0, 0.635),
    (-1.55, 0.665),
    (-1.25, 0.60),
    (-1.0, 0.575),
    (0.25, 0.59),
    (0.62, 0.66),
    (1.0, 0.755),
    (1.6, 0.70),
    (1.9, 0.625),
    (2.1, 0.53),
    (2.22, 0.455),
];
/// Key columns (x): the cowl (the windscreen's foot) below the window base and at the
/// roof's centre line; the top of the windscreen and the foot of the rear window at the roof
/// rail; the rear posts of the rear wheel arches (`post_r`, from the window base up).
const COWL_X: f32 = 0.975;
const COWL_TOP_X: f32 = 1.225;
const WIND_TOP_X: f32 = 0.43;
const QUARTER_X: f32 = -1.13;
const POST_R_X: f32 = -1.85;
/// The roof is the top between the rails, a little inside them (`RAIL` of the script is
/// 0.875 of the half width; the rails themselves stay with the body sides).
const ROOF_INSIDE_RAIL: f32 = 0.875;
/// Faces this little above a level line still count as below it (m).
const LEVEL_SLACK: f32 = 0.02;
/// Floor faces lie below the floor edge plus the first (m) and within the second of the
/// centre line (m).
const FLOOR_ABOVE_EDGE: f32 = 0.04;
const FLOOR_HALF_WIDTH: f32 = 0.6;

/// The panel of a face of the sedan's `Body` node whose corners are `corners` (car frame).
pub fn sedan_body(corners: [Vec3; 3]) -> Panel {
    let c = (corners[0] + corners[1] + corners[2]) / 3.0;
    let height = c.y + GROUND;
    let side = if c.z < 0.0 {
        Panel::BodySideL
    } else {
        Panel::BodySideR
    };
    if height < along(&H1, c.x) + FLOOR_ABOVE_EDGE && c.z.abs() < FLOOR_HALF_WIDTH {
        Panel::Floor
    } else if c.x > COWL_X {
        // Above the window base between the cowl's foot at the rails and at the centre
        // line: the windscreen's frame and the feet of the A pillars.
        let frame = c.x < COWL_TOP_X && height > along(&H5, c.x) + LEVEL_SLACK;
        if frame { side } else { Panel::FrontEnd }
    } else if c.x < POST_R_X {
        Panel::RearEnd
    } else if (QUARTER_X..WIND_TOP_X).contains(&c.x)
        && height > along(&H6, c.x) - LEVEL_SLACK
        && c.z.abs() < ROOF_INSIDE_RAIL * along(&W6, c.x)
    {
        Panel::Roof
    } else {
        side
    }
}

/// The panel of a face of the generated body (no fenders): its part's, else the end or
/// the side it lies on, by the core box.
pub fn generated_body(part: Option<PartKind>, centre: Vec3) -> Panel {
    match part {
        Some(kind) => Panel::of_part(kind),
        None if centre.x > CORE_MAX.x => Panel::FrontEnd,
        None if centre.x < CORE_MIN.x => Panel::RearEnd,
        None if centre.y > CORE_MAX.y => Panel::Roof,
        None if centre.z < 0.0 => Panel::BodySideL,
        None => Panel::BodySideR,
    }
}

/// For each point, the panel that keeps it: the highest ranked panel among the faces that
/// use it; `None` for points of no face in `faces`.
pub fn owners<'a>(
    count: usize,
    faces: impl Iterator<Item = (&'a [u32; 3], &'a Panel)>,
) -> Vec<Option<Panel>> {
    let mut owner: Vec<Option<Panel>> = vec![None; count];
    for (triangle, &panel) in faces {
        for &i in triangle {
            let slot = &mut owner[i as usize];
            if slot.is_none_or(|kept| panel.outranks(kept)) {
                *slot = Some(panel);
            }
        }
    }
    owner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_lists_every_panel_by_its_index() {
        for (i, panel) in Panel::ALL.iter().enumerate() {
            assert_eq!(*panel as usize, i);
        }
    }

    #[test]
    fn the_structure_keeps_shared_points() {
        assert!(Panel::FrontEnd.outranks(Panel::FenderFL));
        assert!(Panel::FenderFL.outranks(Panel::Hood));
        assert!(Panel::BodySideL.outranks(Panel::DoorL));
        assert!(!Panel::BumperF.outranks(Panel::FenderFR));
        // One of two equal ranks, never both.
        assert!(Panel::FrontEnd.outranks(Panel::BodySideL));
        assert!(!Panel::BodySideL.outranks(Panel::FrontEnd));
        assert!(!Panel::Hood.outranks(Panel::Hood));
    }

    #[test]
    fn sedan_bands_split_the_body() {
        let at = |x: f32, height: f32, z: f32| {
            let p = Vec3::new(x, height - GROUND, z);
            sedan_body([p; 3])
        };
        // The front face above the bumper and the strip ahead of the hood.
        assert_eq!(at(2.2, 0.7, 0.2), Panel::FrontEnd);
        assert_eq!(at(2.1, 0.79, 0.0), Panel::FrontEnd);
        // The foot of the A pillar above the window base.
        assert_eq!(at(1.1, 1.05, -0.78), Panel::BodySideL);
        assert_eq!(at(-0.3, 1.45, 0.1), Panel::Roof);
        assert_eq!(at(-0.3, 1.43, 0.6), Panel::BodySideR);
        assert_eq!(at(-0.5, 0.3, -0.89), Panel::BodySideL);
        assert_eq!(at(-2.2, 0.7, 0.0), Panel::RearEnd);
        assert_eq!(at(0.0, 0.2, 0.0), Panel::Floor);
    }

    #[test]
    fn the_generated_body_has_coarse_panels() {
        let surface = crate::car_body::surface();
        for faces in &surface.looks {
            assert_eq!(faces.panels.len(), faces.triangles.len());
        }
        let paint = &surface.looks[crate::car_body::PAINT].panels;
        for panel in [Panel::FrontEnd, Panel::BumperF, Panel::Hood, Panel::RearEnd] {
            assert!(paint.contains(&panel), "{panel:?}");
        }
        assert!(
            !paint
                .iter()
                .any(|p| matches!(p, Panel::FenderFL | Panel::FenderFR))
        );
    }
}
