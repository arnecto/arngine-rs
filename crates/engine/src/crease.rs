//! Crease lines of crumpled sheet metal (spec section 3.12): a few long, authored folds per
//! panel of the sedan, which rise or sink as the metal around them is dented. Like the
//! hood's buckling they are laid over the dented body and follow from the dents alone, so
//! repeated hits only deepen them. Car frame: +x forward, +y up, +z right.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::car_body::{Follower, GLASS, HEADLIGHT, PAINT, Split, Surface, TAILLIGHT};
use crate::damage::{CREASE_HALF_WIDTH, CREASE_MIDDLE_X, CREASE_SIDE_X};

/// A dent below this leaves the metal along a crease flat, and one of `FULL` or more folds
/// it completely (m).
const SLACK: f32 = 0.03;
const FULL: f32 = 0.22;
/// Half the width of a fold (m): a few cells of the body, so that it is a clean line.
const HALF_WIDTH: f32 = 0.085;
/// A point this close to where the body is to be cut counts as lying on the cut, which
/// keeps the pieces from becoming slivers (m).
const ON_CUT: f32 = 0.006;
/// The share of a crease's length over which it fades out at each end.
const TAPER: f32 = 0.2;

/// Which way the sheet faces where a crease lies.
#[derive(Clone, Copy, PartialEq)]
enum Sheet {
    /// Hood, boot lid and roof: the line is drawn in (x, z) and folds along y. The points
    /// must be at least this high.
    Top(f32),
    /// Doors, fenders and quarters, of both sides: the line is drawn in (x, y) and folds
    /// outwards, along z.
    Side,
}

/// One authored fold: a straight line on a sheet and the height of the metal on it (m),
/// negative for a valley.
struct Line {
    sheet: Sheet,
    from: Vec2,
    to: Vec2,
    height: f32,
}

const fn line(sheet: Sheet, from: [f32; 2], to: [f32; 2], height: f32) -> Line {
    Line {
        sheet,
        from: Vec2::from_array(from),
        to: Vec2::from_array(to),
        height,
    }
}

const HOOD: Sheet = Sheet::Top(-0.08);
const BOOT: Sheet = Sheet::Top(0.1);
const ROOF: Sheet = Sheet::Top(0.5);
const SIDE: Sheet = Sheet::Side;

/// The folds of the sedan (`assets/models/make_sedan.py`). On the sides and the roof they
/// are all ridges: a valley would let the lining just inside the skin show through.
const LINES: [Line; 23] = [
    // Hood: two long ridges from the front towards the windscreen.
    line(HOOD, [1.02, -0.5], [1.98, -0.3], 0.05),
    line(HOOD, [1.02, 0.5], [1.98, 0.3], 0.05),
    // Front fenders: folds running down and back over the wheel.
    line(SIDE, [1.72, 0.04], [1.2, -0.02], 0.035),
    line(SIDE, [1.3, 0.09], [0.98, -0.3], 0.045),
    line(SIDE, [1.82, -0.05], [1.5, 0.08], 0.035),
    // Front doors: long diagonals that meet towards the middle of the car.
    line(SIDE, [0.88, 0.1], [-0.1, -0.4], 0.06),
    line(SIDE, [0.84, -0.1], [0.05, -0.47], 0.035),
    line(SIDE, [0.55, 0.11], [-0.15, -0.2], 0.04),
    line(SIDE, [0.8, -0.44], [0.25, -0.2], 0.04),
    // Rear doors: the same, the other way round.
    line(SIDE, [-1.08, 0.09], [-0.25, -0.38], 0.06),
    line(SIDE, [-1.05, -0.12], [-0.35, -0.46], 0.035),
    line(SIDE, [-0.75, 0.11], [-0.22, -0.15], 0.04),
    line(SIDE, [-1.0, -0.4], [-0.5, -0.18], 0.04),
    // Rear quarters.
    line(SIDE, [-1.3, 0.1], [-1.9, -0.08], 0.04),
    line(SIDE, [-1.25, -0.1], [-1.75, 0.12], 0.035),
    line(SIDE, [-1.95, 0.06], [-1.55, -0.04], 0.03),
    // Boot lid.
    line(BOOT, [-1.62, -0.42], [-2.12, -0.3], 0.04),
    line(BOOT, [-1.62, 0.42], [-2.12, 0.3], 0.04),
    line(BOOT, [-2.1, -0.55], [-1.7, -0.05], -0.035),
    line(BOOT, [-2.1, 0.55], [-1.72, 0.08], -0.035),
    // Roof: folds across it and along its edges.
    line(ROOF, [-0.35, -0.55], [-0.2, 0.55], 0.04),
    line(ROOF, [0.3, -0.5], [-0.9, -0.4], 0.035),
    line(ROOF, [0.3, 0.5], [-0.9, 0.4], 0.035),
];

/// Where `p` lies on the sheet of `kind`, if it belongs to it.
fn on_sheet(kind: Sheet, p: Vec3) -> Option<Vec2> {
    match kind {
        Sheet::Top(lowest) if p.y >= lowest => Some(Vec2::new(p.x, p.z)),
        // Only the outer skin of the sides.
        Sheet::Side if p.z.abs() > 0.7 => Some(Vec2::new(p.x, p.y)),
        _ => None,
    }
}

/// Splits the painted triangles of `surface` along the middle and both feet of every
/// crease, so that a fold is a straight chain of edges with flat slopes, whatever way the
/// body's grid runs. The new points lie on old edges, so the shape stays, the surface stays
/// closed, and the points that were there keep their places in the list.
pub fn cut(surface: &mut Surface) {
    // Edges that a triangle of another look shares are left whole.
    let mut other = vec![false; surface.points.len()];
    for faces in surface.looks.iter().skip(PAINT + 1) {
        for &i in faces.triangles.iter().flatten() {
            other[i as usize] = true;
        }
    }
    for line in &LINES {
        for beside in [0.0, HALF_WIDTH, -HALF_WIDTH] {
            cut_along(surface, line, beside, &other);
        }
    }
    // The crease of the buckled hood (`damage::HoodFold`), which only needs the edge.
    for side in [-CREASE_HALF_WIDTH, CREASE_HALF_WIDTH] {
        let apex = line(HOOD, [CREASE_MIDDLE_X, 0.0], [CREASE_SIDE_X, side], 0.0);
        cut_along(surface, &apex, 0.0, &other);
    }
}

/// Cuts along the line that runs `beside` metres beside `line`.
fn cut_along(surface: &mut Surface, line: &Line, beside: f32, other: &[bool]) {
    let along = line.to - line.from;
    let normal = along.perp().normalize();
    let mut cuts: HashMap<(u32, u32), Option<u32>> = HashMap::new();
    let Surface {
        points,
        looks,
        splits,
        ..
    } = surface;
    let faces = &mut looks[PAINT];
    for face in 0..faces.triangles.len() {
        let triangle = faces.triangles[face];
        // The point that cuts each side, the one from corner `i` to the next.
        let split = std::array::from_fn::<_, 3, _>(|i| {
            let (a, b) = (triangle[i], triangle[(i + 1) % 3]);
            *cuts.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let [first, second] = [a.min(b), a.max(b)].map(|i| i as usize);
                if other.get(first) == Some(&true) && other.get(second) == Some(&true) {
                    return None;
                }
                let (p, q) = (points[first], points[second]);
                // The two sides of the car do not share an edge.
                let (from, to) = (on_sheet(line.sheet, p)?, on_sheet(line.sheet, q)?);
                let [d, e] = [from, to].map(|at| (at - line.from).dot(normal) - beside);
                if d.abs() < ON_CUT || e.abs() < ON_CUT || (d > 0.0) == (e > 0.0) {
                    return None;
                }
                let share = d / (d - e);
                let t = (from.lerp(to, share) - line.from).dot(along) / along.length_squared();
                (0.0..=1.0).contains(&t).then(|| {
                    let point = points.len() as u32;
                    points.push(p.lerp(q, share));
                    splits.push(Split {
                        point,
                        ends: [a.min(b), a.max(b)],
                        share,
                    });
                    point
                })
            })
        });
        let cut_sides = split.iter().flatten().count();
        if cut_sides == 0 {
            continue;
        }
        // Turn the corners so that the first cut side comes first and, of two, the
        // uncut side last.
        let turn = (0..3)
            .find(|&i| split[i].is_some() && (cut_sides == 1 || split[(i + 2) % 3].is_none()))
            .unwrap_or(0);
        let [a, b, c] = std::array::from_fn(|i| triangle[(i + turn) % 3]);
        let part = faces.parts[face];
        let mut add = |triangle| {
            faces.triangles.push(triangle);
            faces.parts.push(part);
        };
        match (split[turn], split[(turn + 1) % 3]) {
            (Some(ab), Some(bc)) => {
                add([ab, b, bc]);
                add([a, ab, bc]);
                faces.triangles[face] = [a, bc, c];
            }
            (Some(ab), None) => {
                add([ab, b, c]);
                faces.triangles[face] = [a, ab, c];
            }
            _ => {}
        }
    }
}

/// The points of one crease: each with how far it moves when the crease is fully folded.
struct Fold {
    points: Vec<(usize, Vec3)>,
}

/// The creases of one car body.
#[derive(Default)]
pub struct Creases {
    folds: Vec<Fold>,
    /// The visible pieces laid on the body (handles, mirrors, lamps), which move with the
    /// folded metal. The dark faces and the lining under it do not.
    laid: Vec<Follower>,
}

/// The height of `line` at a point of its sheet: full on the line, straight down to 0
/// `HALF_WIDTH` beside it, fading towards the ends.
fn height_at(line: &Line, at: Vec2) -> f32 {
    let along = line.to - line.from;
    let t = (at - line.from).dot(along) / along.length_squared();
    if !(0.0..=1.0).contains(&t) {
        return 0.0;
    }
    let beside = (at - line.from - along * t).length();
    let across = (1.0 - beside / HALF_WIDTH).max(0.0);
    let ends = (t.min(1.0 - t) / TAPER).min(1.0);
    line.height * across * ends
}

/// How far a point at `p` moves when `line` is fully folded.
fn offset(line: &Line, p: Vec3) -> Vec3 {
    let out = match line.sheet {
        Sheet::Top(_) => Vec3::Y,
        Sheet::Side => Vec3::Z * p.z.signum(),
    };
    on_sheet(line.sheet, p).map_or(Vec3::ZERO, |at| out * height_at(line, at))
}

impl Creases {
    /// For the undamaged `surface`. Glass, lamps and the points that follow others are
    /// not folded by themselves.
    pub fn new(surface: &Surface) -> Self {
        let rest = &surface.points;
        let mut stiff = vec![false; rest.len()];
        for look in [GLASS, HEADLIGHT, TAILLIGHT] {
            for &i in surface.looks[look].triangles.iter().flatten() {
                stiff[i as usize] = true;
            }
        }
        let mut hidden = vec![false; rest.len()];
        let lining = surface.lining.iter().flat_map(|faces| &faces.triangles);
        for &i in surface.inner.iter().chain(lining).flatten() {
            hidden[i as usize] = true;
        }
        for follower in &surface.followers {
            stiff[follower.point as usize] = true;
        }
        let laid = surface
            .followers
            .iter()
            .filter(|follower| !hidden[follower.point as usize])
            .copied()
            .collect();
        // A line drawn on the sides is one fold on each side, so that a dent on one side
        // does not fold the other.
        let folds = LINES
            .iter()
            .flat_map(|line| match line.sheet {
                Sheet::Top(_) => [Some((line, 0.0)), None],
                Sheet::Side => [Some((line, -1.0)), Some((line, 1.0))],
            })
            .flatten()
            .map(|(line, side)| Fold {
                points: rest
                    .iter()
                    .enumerate()
                    .filter(|&(i, p)| !stiff[i] && p.z * side >= 0.0)
                    .filter_map(|(i, &p)| {
                        let by = offset(line, p);
                        (by != Vec3::ZERO).then_some((i, by))
                    })
                    .collect(),
            })
            .collect();
        Self { folds, laid }
    }

    /// Folds `points`, a copy of the body dented into `dented`, along the creases, each as
    /// far as the deepest dent on it asks for.
    pub fn fold(&self, dented: &[Vec3], rest: &[Vec3], points: &mut [Vec3]) {
        for fold in &self.folds {
            let deepest = fold
                .points
                .iter()
                .map(|&(i, _)| dented[i].distance_squared(rest[i]))
                .fold(0.0, f32::max)
                .sqrt();
            let strength = ((deepest - SLACK) / (FULL - SLACK)).clamp(0.0, 1.0);
            if strength == 0.0 {
                continue;
            }
            for &(i, by) in &fold.points {
                points[i] += by * strength;
            }
        }
        for follower in &self.laid {
            let mut folded = Vec3::ZERO;
            for (&anchor, &weight) in follower.anchors.iter().zip(&follower.weights) {
                let anchor = anchor as usize;
                folded += (points[anchor] - dented[anchor]) * weight;
            }
            points[follower.point as usize] += folded;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of points on the left side of the car and one on top of the hood.
    fn sheets() -> Vec<Vec3> {
        let mut points = Vec::new();
        for i in 0..=80 {
            for j in 0..=20 {
                let x = -1.2 + 0.04 * i as f32;
                points.push(Vec3::new(x, -0.5 + 0.03 * j as f32, -0.89));
                points.push(Vec3::new(x, 0.15, -0.6 + 0.06 * j as f32));
            }
        }
        points
    }

    fn folded(rest: &[Vec3], dented: &[Vec3]) -> Vec<Vec3> {
        let creases = Creases::new(&Surface {
            points: rest.to_vec(),
            looks: Default::default(),
            inner: Vec::new(),
            lining: Default::default(),
            followers: Vec::new(),
            hinges: Default::default(),
            splits: Vec::new(),
        });
        let mut points = dented.to_vec();
        creases.fold(dented, rest, &mut points);
        points
    }

    /// `sheets` with the sides of the front door pushed in by `depth`.
    fn side_hit(depth: f32) -> (Vec<Vec3>, Vec<Vec3>) {
        let rest = sheets();
        let dented = rest
            .iter()
            .map(|&p| {
                if p.z < -0.8 && (-0.2..0.9).contains(&p.x) {
                    p + Vec3::Z * depth
                } else {
                    p
                }
            })
            .collect();
        (rest, dented)
    }

    #[test]
    fn a_dent_on_one_side_leaves_the_other_side_flat() {
        let (mut rest, mut dented) = side_hit(0.2);
        let undamaged: Vec<Vec3> = rest
            .iter()
            .filter(|p| p.z < -0.8)
            .map(|&p| Vec3::new(p.x, p.y, -p.z))
            .collect();
        rest.extend(&undamaged);
        dented.extend(&undamaged);
        let points = folded(&rest, &dented);
        assert_eq!(points[points.len() - undamaged.len()..], undamaged);
        assert_ne!(points, dented, "the dented side did not fold");
    }

    #[test]
    fn an_undamaged_or_barely_touched_panel_stays_flat() {
        for depth in [0.0, 0.5 * SLACK] {
            let (rest, dented) = side_hit(depth);
            assert_eq!(folded(&rest, &dented), dented);
        }
    }

    #[test]
    fn cutting_keeps_the_surface_closed_and_its_shape() {
        let mut surface = crate::car_body::surface();
        let area = |s: &Surface| {
            s.triangles()
                .map(|(t, _)| {
                    let [a, b, c] = t.map(|i| s.points[i as usize]);
                    (b - a).cross(c - a).length()
                })
                .sum::<f32>()
        };
        let (before, points) = (area(&surface), surface.points.len());
        cut(&mut surface);
        assert!(surface.points.len() > points + 100);
        assert!((area(&surface) - before).abs() < 1e-3 * before);
        let mut edges = std::collections::HashSet::new();
        for (triangle, _) in surface.triangles() {
            let [a, b, c] = triangle.map(|i| surface.points[i as usize]);
            assert!((b - a).cross(c - a).length() > 1e-7, "degenerate triangle");
            for i in 0..3 {
                assert!(edges.insert((triangle[i], triangle[(i + 1) % 3])));
            }
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        for faces in &surface.looks {
            assert_eq!(faces.triangles.len(), faces.parts.len());
        }
    }

    #[test]
    fn creases_deepen_with_the_dent_and_stay_on_the_damaged_panel() {
        let moved = |depth| {
            let (rest, dented) = side_hit(depth);
            let points = folded(&rest, &dented);
            for (p, d) in points.iter().zip(&dented) {
                if d.z > -0.8 || d.x < -0.4 {
                    assert!(p.y == d.y && p.x == d.x, "{p} {d}");
                }
                if d.y == 0.15 {
                    assert_eq!(p, d, "the hood folded in a side hit");
                }
            }
            let deepest = points
                .iter()
                .zip(&dented)
                .map(|(p, d)| p.distance(*d))
                .fold(0.0, f32::max);
            (points, dented, deepest)
        };
        let (shallow, dented, small) = moved(0.1);
        let (deep, deeper, large) = moved(0.2);
        assert!(small > 0.01 && large > small + 0.01, "{small} {large}");
        // Each point keeps to its side of the flat panel as the dent grows.
        for i in 0..shallow.len() {
            let (a, b) = (shallow[i].z - dented[i].z, deep[i].z - deeper[i].z);
            assert!(a * b >= 0.0, "{a} {b}");
        }
        // Beyond a full fold they grow no more.
        assert!((moved(FULL).2 - moved(1.0).2).abs() < 1e-5);
    }
}
