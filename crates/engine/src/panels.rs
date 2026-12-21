//! Body panels (step D1 of `docs/PLAN_PANEL_CAGE.md`, spec section 3.12): every visible
//! face of the car body belongs to one sheet-metal panel. In the shipped models every panel
//! is a node of its own: the detachable parts, the front fenders and the body's panel nodes
//! (`Body_Front`, `Body_Rear`, `Body_Roof`, `Body_Side_L`, `Body_Side_R`, `Body_Floor`). The
//! generator scripts (`assets/models/make_<type>.py`) split the body into those nodes by
//! bands of x and height taken from their key columns and level lines; the same bands are
//! kept here (`Bands`, per type in `CarType::panels`) as the reference for the tests. Points
//! stay welded, and a point used by faces of two panels belongs to the panel of the higher
//! rank. Car frame: +x forward, +y up, +z right.

use glam::Vec3;

use crate::car_body::PartKind;
#[cfg(test)]
use crate::car_body::along;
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

/// How high the model's ground is below the car frame's origin (m): the generator scripts
/// give heights above the ground, the car frame has its origin `GROUND` above it (both
/// models stand on their wheels the same way).
#[cfg(test)]
const GROUND: f32 = 0.845;
/// The roof is the top between the rails, a little inside them (`RAIL` of both scripts is
/// 0.875 of the half width; the rails themselves stay with the body sides).
#[cfg(test)]
const ROOF_INSIDE_RAIL: f32 = 0.875;
/// Faces this little above a level line still count as below it (m).
#[cfg(test)]
const LEVEL_SLACK: f32 = 0.02;
/// Floor faces lie below the floor edge plus the first (m) and within the second of the
/// centre line (m).
#[cfg(test)]
const FLOOR_ABOVE_EDGE: f32 = 0.04;
#[cfg(test)]
const FLOOR_HALF_WIDTH: f32 = 0.6;

/// Where the panels of a car type's body lie: level lines and key columns of its
/// generator script (`assets/models/make_<type>.py`), heights above the model's ground.
/// Each type has one in the registry (`CarType::panels`). The level lines are straight
/// between their points (the scripts' curves are smooth through the same points; a band
/// needs no more).
#[cfg(test)]
#[derive(Debug)]
pub struct Bands {
    /// Level line 1, the floor edge: (x, height).
    pub floor_edge: &'static [(f32, f32)],
    /// Level line 5, the window base (the hood's edge at the front).
    pub window_base: &'static [(f32, f32)],
    /// Level line 6, the roof rail.
    pub roof_rail: &'static [(f32, f32)],
    /// Half width of the roof rail (`W6`): (x, half width).
    pub rail_half_width: &'static [(f32, f32)],
    /// The cowl (the windscreen's foot) at the window base and at the roof's centre line.
    pub cowl_x: f32,
    pub cowl_top_x: f32,
    /// The top of the windscreen at the roof's centre line: the roof's front.
    pub wind_top_x: f32,
    /// The roof's rear: the foot of the rear window (sedan) or behind the whole car.
    pub roof_rear_x: f32,
    /// The rear posts of the rear wheel arches (`post_r`, at the window base): the rear end
    /// starts behind them.
    pub post_r_x: f32,
    /// Whether the rear end stops at the window base, the body above it belonging to the
    /// sides (a tailgate with pillars beside it), instead of reaching up to the roof (a
    /// boot with a rear deck).
    pub rear_end_below_window: bool,
}

#[cfg(test)]
impl Bands {
    /// The panel of a face of the body whose corners are `corners` (car frame).
    pub fn body(&self, corners: [Vec3; 3]) -> Panel {
        let c = (corners[0] + corners[1] + corners[2]) / 3.0;
        let height = c.y + GROUND;
        let side = if c.z < 0.0 {
            Panel::BodySideL
        } else {
            Panel::BodySideR
        };
        if height < along(self.floor_edge, c.x) + FLOOR_ABOVE_EDGE && c.z.abs() < FLOOR_HALF_WIDTH {
            Panel::Floor
        } else if c.x > self.cowl_x {
            // Above the window base between the cowl's foot at the rails and at the centre
            // line: the windscreen's frame and the feet of the A pillars.
            let frame =
                c.x < self.cowl_top_x && height > along(self.window_base, c.x) + LEVEL_SLACK;
            if frame { side } else { Panel::FrontEnd }
        } else if (self.roof_rear_x..self.wind_top_x).contains(&c.x)
            && height > along(self.roof_rail, c.x) - LEVEL_SLACK
            && c.z.abs() < ROOF_INSIDE_RAIL * along(self.rail_half_width, c.x)
        {
            Panel::Roof
        } else if c.x < self.post_r_x
            && (!self.rear_end_below_window || height < along(self.window_base, c.x) + LEVEL_SLACK)
        {
            Panel::RearEnd
        } else {
            side
        }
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
    use crate::car_type::CarType;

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
            CarType::Sedan.panels().body([p; 3])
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
    fn crossover_bands_split_the_body() {
        let at = |x: f32, height: f32, z: f32| {
            let p = Vec3::new(x, height - GROUND, z);
            CarType::Crossover.panels().body([p; 3])
        };
        assert_eq!(at(2.25, 0.8, 0.2), Panel::FrontEnd);
        assert_eq!(at(2.15, 0.95, 0.0), Panel::FrontEnd);
        assert_eq!(at(1.05, 1.2, -0.8), Panel::BodySideL);
        // The roof is long: it reaches over the rear seats to the tailgate's lip.
        assert_eq!(at(-0.3, 1.66, 0.1), Panel::Roof);
        assert_eq!(at(-1.95, 1.64, 0.2), Panel::Roof);
        assert_eq!(at(-0.3, 1.57, 0.68), Panel::BodySideR);
        assert_eq!(at(-0.5, 0.45, -0.9), Panel::BodySideL);
        // Beside the tailgate: the rear end below the window base, the D pillar above it.
        assert_eq!(at(-2.2, 0.8, 0.8), Panel::RearEnd);
        assert_eq!(at(-2.15, 1.35, -0.8), Panel::BodySideL);
        assert_eq!(at(0.0, 0.26, 0.0), Panel::Floor);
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
