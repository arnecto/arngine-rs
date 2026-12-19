//! Geometry of the car body (spec section 3.12, step 3), generated in code: a simple
//! car-like silhouette (nose, bonnet, cabin, boot) as the closed surface of a deformed box
//! grid, and the convex collision parts that cover it. No window, GPU or physics library.
//! Car frame: +x forward, +y up, +z right.

use glam::Vec3;

/// Half of the body length.
pub const HALF_LENGTH: f32 = 2.25;
/// Half of the body width at the sills.
pub const HALF_WIDTH: f32 = 0.9;

/// Grid cells along the length (0.15 m each), from the sill to the belt line, from the
/// belt line to the top, and across the width.
const CELLS_X: usize = 30;
const CELLS_LOW: usize = 4;
const CELLS_HIGH: usize = 3;
const CELLS_Y: usize = CELLS_LOW + CELLS_HIGH;
const CELLS_Z: usize = 12;

/// Side profile of the top: (x, y), from the tail to the nose.
const TOP_PROFILE: [(f32, f32); 6] = [
    (-2.25, 0.14),
    (-1.5, 0.18),
    (-0.9, 0.55),
    (0.15, 0.55),
    (0.75, 0.14),
    (2.25, -0.02),
];
const BELT_HEIGHT: f32 = 0.1;

fn top(x: f32) -> f32 {
    for pair in TOP_PROFILE.windows(2) {
        let [(x0, y0), (x1, y1)] = [pair[0], pair[1]];
        if x <= x1 {
            return y0 + (y1 - y0) * ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
        }
    }
    TOP_PROFILE[TOP_PROFILE.len() - 1].1
}

fn belt(x: f32) -> f32 {
    (top(x) - 0.06).min(BELT_HEIGHT)
}

fn bottom(x: f32) -> f32 {
    // Cut away under the nose and the tail.
    -0.40 + 0.3 * (x.abs() - 1.95).max(0.0)
}

/// Half width at station `x` and height `y`: narrower towards the ends and above the belt.
fn half_width(x: f32, y: f32) -> f32 {
    let ends = (x.abs() - 1.65).max(0.0) * 0.15;
    let greenhouse = 0.22 * ((y - belt(x)) / 0.45).clamp(0.0, 1.0);
    HALF_WIDTH - ends - greenhouse
}

fn grid_point(i: usize, j: usize, k: usize) -> Vec3 {
    let x = -HALF_LENGTH + 2.0 * HALF_LENGTH * i as f32 / CELLS_X as f32;
    let y = if j <= CELLS_LOW {
        bottom(x) + (belt(x) - bottom(x)) * j as f32 / CELLS_LOW as f32
    } else {
        belt(x) + (top(x) - belt(x)) * (j - CELLS_LOW) as f32 / CELLS_HIGH as f32
    };
    let across = 2.0 * k as f32 / CELLS_Z as f32 - 1.0;
    Vec3::new(x, y, across * half_width(x, y))
}

/// A part of the body that can come loose and break off (spec 3.12, step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    FrontBumper,
    RearBumper,
    Hood,
    LeftDoor,
    RightDoor,
}

/// How far the dark surface under a missing part is sunk into the body, and the thickness
/// of a part's collision shape, in metres.
const RECESS: f32 = 0.07;

impl PartKind {
    /// All parts, in the fixed order in which they are updated, created and hashed.
    pub const ALL: [Self; 5] = [
        Self::FrontBumper,
        Self::RearBumper,
        Self::Hood,
        Self::LeftDoor,
        Self::RightDoor,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FrontBumper => "front bumper",
            Self::RearBumper => "rear bumper",
            Self::Hood => "hood",
            Self::LeftDoor => "left door",
            Self::RightDoor => "right door",
        }
    }

    /// Offset from the outer surface of the part into the car.
    pub fn inward(self) -> Vec3 {
        RECESS
            * match self {
                Self::FrontBumper => Vec3::NEG_X,
                Self::RearBumper => Vec3::X,
                Self::Hood => Vec3::NEG_Y,
                Self::LeftDoor => Vec3::Z,
                Self::RightDoor => Vec3::NEG_Z,
            }
    }
}

/// The part that a face cell belongs to, if any.
fn part_of(axis: usize, max_side: bool, cell: [usize; 3]) -> Option<PartKind> {
    let [i, j, k] = cell;
    if axis == 2 && (13..20).contains(&i) && (1..CELLS_Y - 1).contains(&j) {
        Some(if max_side {
            PartKind::RightDoor
        } else {
            PartKind::LeftDoor
        })
    } else if axis == 1 && max_side && (20..28).contains(&i) && (1..CELLS_Z - 1).contains(&k) {
        Some(PartKind::Hood)
    } else if i >= CELLS_X - 2 && j < CELLS_LOW {
        Some(PartKind::FrontBumper)
    } else if i < 2 && j < CELLS_LOW - 1 {
        Some(PartKind::RearBumper)
    } else {
        None
    }
}

/// The surface of the undamaged body: welded points and counter-clockwise triangles,
/// painted panels and windows separately.
#[derive(Clone)]
pub struct Surface {
    pub points: Vec<Vec3>,
    pub paint: Vec<[u32; 3]>,
    pub glass: Vec<[u32; 3]>,
    /// The detachable part of each triangle of `paint` and of `glass`.
    pub paint_part: Vec<Option<PartKind>>,
    pub glass_part: Vec<Option<PartKind>>,
    /// The dark faces under the removable parts. Empty for the generated body, whose
    /// renderer makes them when a part is missing.
    pub inner: Vec<[u32; 3]>,
    /// (point of `inner`, point of a part): the first moves exactly as the second, so the
    /// inner faces stay behind the surface when dented.
    pub followers: Vec<(u32, u32)>,
}

impl Surface {
    /// All triangles with their detachable part: paint first, then glass.
    pub fn triangles(&self) -> impl Iterator<Item = ([u32; 3], Option<PartKind>)> + '_ {
        let paint = self.paint.iter().zip(&self.paint_part);
        let glass = self.glass.iter().zip(&self.glass_part);
        paint
            .chain(glass)
            .map(|(&triangle, &part)| (triangle, part))
    }

    /// For each point, the part whose triangles alone use it (`None` on a part's border).
    pub fn interior_points(&self) -> Vec<Option<PartKind>> {
        let mut owners: Vec<Option<Option<PartKind>>> = vec![None; self.points.len()];
        for (triangle, part) in self.triangles() {
            for index in triangle {
                let owner = &mut owners[index as usize];
                *owner = Some(match *owner {
                    None => part,
                    Some(previous) if previous == part => part,
                    Some(_) => None,
                });
            }
        }
        owners.into_iter().map(Option::flatten).collect()
    }
}

/// Whether the grid cell starting at `cell` of the face across `axis` is a window.
fn is_window(axis: usize, max_side: bool, cell: [usize; 3]) -> bool {
    let [i, j, k] = cell;
    match (axis, max_side) {
        // Side windows between the pillars, above the belt line.
        (2, _) => (CELLS_LOW..CELLS_Y - 1).contains(&j) && (7..18).contains(&i) && i != 12,
        // Windscreen and rear window.
        (1, true) => {
            ((16..20).contains(&i) || (5..9).contains(&i)) && (1..CELLS_Z - 1).contains(&k)
        }
        _ => false,
    }
}

pub fn surface() -> Surface {
    let cells = [CELLS_X, CELLS_Y, CELLS_Z];
    let mut lookup =
        vec![u32::MAX; (CELLS_X + 1) * (CELLS_Y + 1) * (CELLS_Z + 1)].into_boxed_slice();
    let mut surface = Surface {
        points: Vec::new(),
        paint: Vec::new(),
        glass: Vec::new(),
        paint_part: Vec::new(),
        glass_part: Vec::new(),
        inner: Vec::new(),
        followers: Vec::new(),
    };
    for axis in 0..3 {
        // (u, v, axis) is a right-handed frame, and the grid keeps its orientation.
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for max_side in [false, true] {
            for a in 0..cells[u] {
                for b in 0..cells[v] {
                    let mut cell = [0; 3];
                    cell[axis] = if max_side { cells[axis] } else { 0 };
                    cell[u] = a;
                    cell[v] = b;
                    let mut corners = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(du, dv)| {
                        let mut at = cell;
                        at[u] += du;
                        at[v] += dv;
                        let [i, j, k] = at;
                        let slot = (i * (CELLS_Y + 1) + j) * (CELLS_Z + 1) + k;
                        if lookup[slot] == u32::MAX {
                            lookup[slot] = surface.points.len() as u32;
                            surface.points.push(grid_point(i, j, k));
                        }
                        lookup[slot]
                    });
                    if !max_side {
                        corners.reverse();
                    }
                    let [p, q, r, s] = corners;
                    let (list, parts) = if is_window(axis, max_side, cell) {
                        (&mut surface.glass, &mut surface.glass_part)
                    } else {
                        (&mut surface.paint, &mut surface.paint_part)
                    };
                    parts.extend([part_of(axis, max_side, cell); 2]);
                    // Alternating diagonals crumple less regularly.
                    if (a + b) % 2 == 0 {
                        list.extend([[p, q, r], [p, r, s]]);
                    } else {
                        list.extend([[p, q, s], [q, r, s]]);
                    }
                }
            }
        }
    }
    surface
}

/// Where a collision part sits along the car; the front and rear ends crumple.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Front,
    Cabin,
    Rear,
}

/// One convex collision part: the hull of `points`, in the car frame.
#[derive(Clone, Debug)]
pub struct Part {
    pub section: Section,
    pub points: Vec<Vec3>,
}

/// The hull points of a block between two stations and two widths (fractions of the half
/// width), from `low(x)` to `high(x)`.
fn block(
    section: Section,
    stations: &[f32],
    across: [f32; 2],
    low: fn(f32) -> f32,
    high: fn(f32) -> f32,
) -> Part {
    let mut points = Vec::with_capacity(stations.len() * 4);
    for &x in stations {
        for y in [low(x), high(x)] {
            for fraction in across {
                points.push(Vec3::new(x, y, fraction * half_width(x, y)));
            }
        }
    }
    Part { section, points }
}

/// The collision parts of the undamaged body: three across each end, six in the cabin
/// (three per side) and two for the roof.
pub fn collision_parts() -> Vec<Part> {
    let mut parts = Vec::with_capacity(14);
    let third = 1.0 / 3.0;
    for across in [[-1.0, -third], [-third, third], [third, 1.0]] {
        parts.push(block(
            Section::Front,
            &[0.9, 1.65, HALF_LENGTH],
            across,
            bottom,
            top_below_windows,
        ));
        parts.push(block(
            Section::Rear,
            &[-HALF_LENGTH, -1.65, -0.9],
            across,
            bottom,
            top_below_windows,
        ));
    }
    for across in [[-1.0, 0.0], [0.0, 1.0]] {
        for stations in [[-0.9, -0.3], [-0.3, 0.3], [0.3, 0.9]] {
            parts.push(block(Section::Cabin, &stations, across, bottom, belt));
        }
        parts.push(block(
            Section::Cabin,
            &[-1.5, -0.9, 0.15, 0.75],
            across,
            belt,
            top,
        ));
    }
    parts
}

/// The top of the two ends, without the part of the rear window that reaches into them.
fn top_below_windows(x: f32) -> f32 {
    top(x).min(0.18)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_is_closed_and_faces_outwards() {
        let surface = surface();
        let mut edges = std::collections::HashSet::new();
        let mut volume = 0.0;
        for triangle in surface.paint.iter().chain(&surface.glass) {
            let [a, b, c] = triangle.map(|i| surface.points[i as usize]);
            assert!((b - a).cross(c - a).length() > 1e-6, "degenerate triangle");
            volume += a.dot(b.cross(c)) / 6.0;
            for i in 0..3 {
                assert!(edges.insert((triangle[i], triangle[(i + 1) % 3])));
            }
        }
        // Closed: every edge has its opposite.
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        assert!((4.0..9.0).contains(&volume), "volume {volume}");
        assert!(!surface.glass.is_empty());
    }

    #[test]
    fn parts_stay_within_the_body() {
        for part in collision_parts() {
            for p in part.points {
                assert!(p.x.abs() <= HALF_LENGTH && p.z.abs() <= HALF_WIDTH);
                assert!((-0.45..=0.56).contains(&p.y), "{p}");
            }
        }
    }
}
