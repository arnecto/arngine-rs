//! Geometry of the car body (spec section 3.12, step 3): the surface type, a simple
//! car-like silhouette (nose, bonnet, cabin, boot) generated in code as the fallback, and
//! the convex collision parts that cover it or a loaded car model. No window, GPU or
//! physics library. Car frame: +x forward, +y up, +z right.

use glam::Vec3;

use crate::panels::{self, Panel};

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
    LeftRearDoor,
    RightRearDoor,
    Trunk,
}

/// The number of detachable parts.
pub const PART_COUNT: usize = 8;

/// The looks of the visible surface, as indices into `Surface::looks`.
pub const PAINT: usize = 0;
pub const GLASS: usize = 1;
pub const TRIM: usize = 2;
pub const CHROME: usize = 3;
pub const HEADLIGHT: usize = 4;
pub const TAILLIGHT: usize = 5;
/// Dark surfaces that belong to the look of the car (bars of an intake).
pub const DARK: usize = 6;
pub const LOOK_COUNT: usize = 7;
/// The number of flat colours of the cabin (door jambs, lining, seats, plastic, floor).
pub const CABIN_COLOUR_COUNT: usize = 5;

/// How far the dark surface under a missing part is sunk into the body, and the thickness
/// of a part's collision shape, in metres.
const RECESS: f32 = 0.07;

impl PartKind {
    /// All parts, in the fixed order in which they are updated, created and hashed.
    /// New parts go at the end: the index of a part is `kind as usize`.
    pub const ALL: [Self; PART_COUNT] = [
        Self::FrontBumper,
        Self::RearBumper,
        Self::Hood,
        Self::LeftDoor,
        Self::RightDoor,
        Self::LeftRearDoor,
        Self::RightRearDoor,
        Self::Trunk,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FrontBumper => "front bumper",
            Self::RearBumper => "rear bumper",
            Self::Hood => "hood",
            Self::LeftDoor => "left door",
            Self::RightDoor => "right door",
            Self::LeftRearDoor => "left rear door",
            Self::RightRearDoor => "right rear door",
            Self::Trunk => "boot lid",
        }
    }

    /// Offset from the outer surface of the part into the car.
    pub fn inward(self) -> Vec3 {
        RECESS
            * match self {
                Self::FrontBumper => Vec3::NEG_X,
                Self::RearBumper => Vec3::X,
                Self::Hood | Self::Trunk => Vec3::NEG_Y,
                Self::LeftDoor | Self::LeftRearDoor => Vec3::Z,
                Self::RightDoor | Self::RightRearDoor => Vec3::NEG_Z,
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

/// The triangles of one look, and the detachable part and the panel of each.
#[derive(Clone, Default)]
pub struct Faces {
    pub triangles: Vec<[u32; 3]>,
    pub parts: Vec<Option<PartKind>>,
    pub panels: Vec<Panel>,
}

/// A point that is not dented by itself but moves with the body surface next to it: it is
/// displaced by the weighted mean of the displacements of three surface points (a point of
/// the triangle it lies on), so it stays on its side of that triangle.
#[derive(Clone, Copy, Debug)]
pub struct Follower {
    pub point: u32,
    pub anchors: [u32; 3],
    pub weights: [f32; 3],
}

/// A point made by cutting the edge between two others (`crease::cut`): `share` of the way
/// from the first to the second. Shading treats it as part of that edge while it is flat.
#[derive(Clone, Copy, Debug)]
pub struct Split {
    pub point: u32,
    pub ends: [u32; 2],
    pub share: f32,
}

/// The surface of the undamaged body: welded points and counter-clockwise triangles, one
/// list per look.
#[derive(Clone)]
pub struct Surface {
    pub points: Vec<Vec3>,
    pub looks: [Faces; LOOK_COUNT],
    /// The dark faces under the removable parts. Empty for the generated body, whose
    /// renderer makes them when a part is missing.
    pub inner: Vec<[u32; 3]>,
    /// The door jambs, B pillars and door cards, by cabin colour. They deform with the body
    /// and go with their parts, but are not part of the visible surface: they add nothing to
    /// the physics of a part. Empty for the generated body.
    pub lining: [Faces; CABIN_COLOUR_COUNT],
    /// The points of `inner`, of `lining` and of the pieces laid on the body (lamps, grilles,
    /// handles, mirrors).
    pub followers: Vec<Follower>,
    /// Where each part is hinged: a surface point, by `PartKind`. `None` for a part
    /// whose hinge follows from its shape (the bumpers, and the generated body).
    pub hinges: [Option<u32>; PART_COUNT],
    /// The points made by cutting edges, each after the ends of its edge.
    pub splits: Vec<Split>,
}

impl Surface {
    /// All visible triangles with their detachable part, look by look (paint first).
    pub fn triangles(&self) -> impl Iterator<Item = ([u32; 3], Option<PartKind>)> + '_ {
        self.looks.iter().flat_map(|faces| {
            faces
                .triangles
                .iter()
                .zip(&faces.parts)
                .map(|(&triangle, &part)| (triangle, part))
        })
    }

    /// Gives the visible triangles of `kind` their own copies of the points they share
    /// with other triangles, so that the part can move away from them without dragging
    /// them along. The copies are dented like the originals, being at the same places.
    pub fn unweld(&mut self, kind: PartKind) {
        let mut shared = vec![false; self.points.len()];
        for (triangle, part) in self.triangles() {
            if part != Some(kind) {
                for index in triangle {
                    shared[index as usize] = true;
                }
            }
        }
        let mut copies = vec![None; self.points.len()];
        for faces in &mut self.looks {
            for (triangle, &part) in faces.triangles.iter_mut().zip(&faces.parts) {
                if part != Some(kind) {
                    continue;
                }
                for index in triangle {
                    let old = *index as usize;
                    if shared.get(old) != Some(&true) {
                        continue;
                    }
                    *index = *copies[old].get_or_insert_with(|| {
                        self.points.push(self.points[old]);
                        self.points.len() as u32 - 1
                    });
                }
            }
        }
        for i in 0..self.splits.len() {
            let split = self.splits[i];
            if let Some(Some(point)) = copies.get(split.point as usize).copied() {
                let ends = split
                    .ends
                    .map(|end| copies.get(end as usize).copied().flatten().unwrap_or(end));
                self.splits.push(Split {
                    point,
                    ends,
                    ..split
                });
            }
        }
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
        looks: Default::default(),
        inner: Vec::new(),
        lining: Default::default(),
        followers: Vec::new(),
        hinges: [None; PART_COUNT],
        splits: Vec::new(),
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
                    let look = if is_window(axis, max_side, cell) {
                        GLASS
                    } else {
                        PAINT
                    };
                    let part = part_of(axis, max_side, cell);
                    let centre = [p, q, r, s]
                        .iter()
                        .map(|&i| surface.points[i as usize])
                        .sum::<Vec3>()
                        / 4.0;
                    let faces = &mut surface.looks[look];
                    let list = &mut faces.triangles;
                    faces.parts.extend([part; 2]);
                    faces
                        .panels
                        .extend([panels::generated_body(part, centre); 2]);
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

/// The shape that the collision parts of one body are cut from: heights and half widths
/// along the car, and where the blocks end.
pub struct Profile {
    bottom: fn(f32) -> f32,
    belt: fn(f32) -> f32,
    top: fn(f32) -> f32,
    /// The top of the two ends, without the part of the rear window that reaches into them.
    end_top: fn(f32) -> f32,
    half_width: fn(f32, f32) -> f32,
    roof_stations: [f32; 4],
    /// How far the body reaches towards the nose and towards the tail (both positive), in
    /// metres.
    nose: f32,
    tail: f32,
}

/// The body generated by `surface`.
pub const GENERATED: Profile = Profile {
    bottom,
    belt,
    top,
    end_top: top_below_windows,
    half_width,
    roof_stations: [-1.5, -0.9, 0.15, 0.75],
    nose: HALF_LENGTH,
    tail: HALF_LENGTH,
};

/// The sedan model (`assets/models/make_sedan.py`, heights there less 0.845).
pub const SEDAN: Profile = Profile {
    bottom: sedan_bottom,
    belt: sedan_belt,
    top: sedan_top,
    end_top: sedan_end_top,
    half_width: sedan_half_width,
    roof_stations: [-1.55, -0.65, 0.15, 0.95],
    nose: HALF_LENGTH,
    tail: HALF_LENGTH,
};

/// The crossover model (`assets/models/make_crossover.py`, heights there less 0.845).
pub const CROSSOVER: Profile = Profile {
    bottom: crossover_bottom,
    belt: crossover_belt,
    top: crossover_top,
    end_top: crossover_end_top,
    half_width: crossover_half_width,
    roof_stations: [-2.08, -1.1, 0.1, 1.05],
    nose: 2.31,
    tail: 2.25,
};

/// Linear interpolation through (x, value) points in rising x, clamped at the ends.
pub(crate) fn along(points: &[(f32, f32)], x: f32) -> f32 {
    let mut previous = points[0];
    if x <= previous.0 {
        return previous.1;
    }
    for &(x1, y1) in &points[1..] {
        let (x0, y0) = previous;
        if x <= x1 {
            return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
        }
        previous = (x1, y1);
    }
    previous.1
}

/// Above the visual sill (-0.64), which keeps the clearance over the ground when the
/// suspension is compressed; raised under the nose and the tail.
fn sedan_bottom(x: f32) -> f32 {
    -0.52 + 0.1 * (x.abs() - 1.95).max(0.0)
}

/// The window base, and the edge of the hood and the boot lid.
fn sedan_belt(x: f32) -> f32 {
    along(
        &[
            (-2.25, 0.01),
            (-1.7, 0.2),
            (-1.0, 0.215),
            (-0.2, 0.18),
            (0.5, 0.155),
            (1.0, 0.14),
            (1.41, 0.085),
            (1.85, -0.07),
            (2.25, -0.23),
        ],
        x,
    )
}

/// The centre line of the roof, the hood and the boot.
fn sedan_top(x: f32) -> f32 {
    along(
        &[
            (-2.25, 0.215),
            (-1.72, 0.32),
            (-1.4, 0.475),
            (-1.14, 0.575),
            (-0.65, 0.635),
            (-0.2, 0.64),
            (0.15, 0.635),
            (0.43, 0.56),
            (0.9, 0.335),
            (1.41, 0.15),
            (1.79, 0.07),
            (2.25, -0.07),
        ],
        x,
    )
}

/// The side edges of the hood and the boot lid.
fn sedan_end_top(x: f32) -> f32 {
    along(
        &[
            (-2.25, 0.18),
            (-1.65, 0.28),
            (-0.9, 0.2),
            (0.9, 0.2),
            (1.41, 0.12),
            (1.79, 0.03),
            (2.25, -0.09),
        ],
        x,
    )
}

fn sedan_half_width(x: f32, y: f32) -> f32 {
    let side = along(
        &[
            (-2.25, 0.66),
            (-2.1, 0.785),
            (-1.9, 0.845),
            (-1.6, 0.885),
            (-1.0, 0.895),
            (1.0, 0.895),
            (1.6, 0.885),
            (1.9, 0.845),
            (2.1, 0.73),
            (2.25, 0.62),
        ],
        x,
    );
    // Narrower from the window base to the roof rail.
    let base = sedan_belt(x);
    let rail = (sedan_top(x) - 0.06).max(base + 0.1);
    side - (side - 0.6).max(0.0) * ((y - base) / (rail - base)).clamp(0.0, 1.0)
}

/// Above the visual sill (-0.585, 0.06 m above the sedan's), as the sedan's is.
fn crossover_bottom(x: f32) -> f32 {
    -0.46 + 0.1 * (x.abs() - 1.95).max(0.0)
}

/// The window base (level line 5 of the script), which is also the edge of the hood.
fn crossover_belt(x: f32) -> f32 {
    along(
        &[
            (-2.25, 0.275),
            (-2.15, 0.285),
            (-1.9, 0.315),
            (-1.5, 0.33),
            (-1.0, 0.325),
            (0.0, 0.30),
            (0.8, 0.27),
            (1.0, 0.255),
            (1.15, 0.235),
            (1.4, 0.19),
            (1.7, 0.14),
            (2.0, 0.09),
            (2.15, 0.065),
            (2.25, 0.055),
        ],
        x,
    )
}

/// The centre line of the roof, the hood and the tailgate (level line 7).
fn crossover_top(x: f32) -> f32 {
    along(
        &[
            (-2.25, 0.74),
            (-2.15, 0.77),
            (-2.0, 0.792),
            (-1.6, 0.81),
            (-1.0, 0.819),
            (-0.2, 0.82),
            (0.1, 0.815),
            (0.27, 0.795),
            (0.45, 0.745),
            (0.7, 0.635),
            (0.95, 0.485),
            (1.1, 0.375),
            (1.15, 0.32),
            (1.3, 0.31),
            (1.6, 0.295),
            (1.9, 0.265),
            (2.1, 0.225),
            (2.2, 0.195),
            (2.25, 0.175),
        ],
        x,
    )
}

/// The side edges of the hood, and the top of the rear end below the rear window.
fn crossover_end_top(x: f32) -> f32 {
    along(
        &[
            (-2.25, 0.28),
            (-1.65, 0.32),
            (-0.9, 0.325),
            (0.9, 0.30),
            (1.15, 0.295),
            (1.65, 0.245),
            (2.1, 0.185),
            (2.31, 0.15),
        ],
        x,
    )
}

/// Narrower than the model's body side by a centimetre, narrower from the shoulder to the
/// window base, and from there to the roof rail.
fn crossover_half_width(x: f32, y: f32) -> f32 {
    let side = along(
        &[
            (-2.25, 0.60),
            (-2.12, 0.76),
            (-1.9, 0.855),
            (-1.6, 0.885),
            (-1.0, 0.895),
            (1.0, 0.895),
            (1.6, 0.885),
            (1.9, 0.865),
            (2.05, 0.84),
            (2.18, 0.76),
            (2.31, 0.58),
        ],
        x,
    );
    let window = along(
        &[
            (-2.25, 0.69),
            (-2.0, 0.79),
            (-1.6, 0.825),
            (-1.0, 0.835),
            (1.0, 0.83),
            (1.6, 0.805),
            (1.9, 0.785),
            (2.1, 0.74),
            (2.25, 0.69),
        ],
        x,
    )
    .min(side);
    let base = crossover_belt(x);
    let shoulder = base - 0.13;
    let rail = (crossover_top(x) - 0.10).max(base + 0.1);
    if y <= shoulder {
        side
    } else if y <= base {
        side + (window - side) * (y - shoulder) / (base - shoulder)
    } else {
        window - (window - 0.56).max(0.0) * ((y - base) / (rail - base)).clamp(0.0, 1.0)
    }
}

/// The hull points of a block between stations and two widths (fractions of the half
/// width), from `low(x)` to `high(x)`.
fn block(
    profile: &Profile,
    section: Section,
    stations: &[f32],
    across: [f32; 2],
    low: fn(f32) -> f32,
    high: fn(f32) -> f32,
) -> Part {
    let mut points = Vec::with_capacity(stations.len() * 4 + END_ROUNDING.len() * 2);
    for &x in stations {
        // The end of the car is rounded from bottom to top, so the car cannot stand on it.
        let heights: &[f32] = if x == profile.nose || x == -profile.tail {
            &END_ROUNDING
        } else {
            &[0.0, 1.0]
        };
        for &along in heights {
            let (bottom, top) = (low(x), high(x));
            let y = bottom + (top - bottom) * along;
            let middle = 2.0 * along - 1.0;
            let x = x - x.signum() * END_BULGE * middle * middle;
            for fraction in across {
                points.push(Vec3::new(x, y, fraction * (profile.half_width)(x, y)));
            }
        }
    }
    Part { section, points }
}

/// How far the bottom and top edges of each end of the collision body are set back from
/// its middle height, in metres.
const END_BULGE: f32 = 0.04;
/// Heights between the bottom and the top of an end at which the rounding has points.
const END_ROUNDING: [f32; 7] = [0.0, 0.15, 0.32, 0.5, 0.68, 0.85, 1.0];

/// The collision parts of the undamaged body: three across each end, six in the cabin
/// (three per side) and two for the roof.
pub fn collision_parts(profile: &Profile) -> Vec<Part> {
    let mut parts = Vec::with_capacity(14);
    let third = 1.0 / 3.0;
    let &Profile {
        bottom,
        belt,
        top,
        end_top,
        roof_stations,
        nose,
        tail,
        ..
    } = profile;
    for across in [[-1.0, -third], [-third, third], [third, 1.0]] {
        parts.push(block(
            profile,
            Section::Front,
            &[0.9, 1.65, nose],
            across,
            bottom,
            end_top,
        ));
        parts.push(block(
            profile,
            Section::Rear,
            &[-tail, -1.65, -0.9],
            across,
            bottom,
            end_top,
        ));
    }
    for across in [[-1.0, 0.0], [0.0, 1.0]] {
        for stations in [[-0.9, -0.3], [-0.3, 0.3], [0.3, 0.9]] {
            parts.push(block(
                profile,
                Section::Cabin,
                &stations,
                across,
                bottom,
                belt,
            ));
        }
        parts.push(block(
            profile,
            Section::Cabin,
            &roof_stations,
            across,
            belt,
            top,
        ));
    }
    parts
}

/// The top of the two ends of the generated body.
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
        for (triangle, _) in surface.triangles() {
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
        assert!(!surface.looks[GLASS].triangles.is_empty());
    }

    #[test]
    fn parts_stay_within_the_body() {
        for (profile, floor, roof) in [
            (&GENERATED, -0.45, 0.56),
            (&SEDAN, -0.52, 0.65),
            (&CROSSOVER, -0.46, 0.83),
        ] {
            for part in collision_parts(profile) {
                assert!(part.points.len() <= 32);
                for p in part.points {
                    assert!(
                        (-profile.tail..=profile.nose).contains(&p.x) && p.z.abs() <= HALF_WIDTH
                    );
                    assert!((floor..=roof).contains(&p.y), "{p}");
                }
            }
        }
    }
}
