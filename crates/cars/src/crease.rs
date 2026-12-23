//! Crease lines of crumpled sheet metal (spec section 3.12). On the hood, boot lid and roof
//! they are a few long, authored folds, which rise or sink as the metal around them is
//! dented; like the hood's buckling they are laid over the dented body and follow from the
//! dents alone, so repeated hits only deepen them. The folds of the sides follow from where
//! they were hit (`side_crease`). Car frame: +x forward, +y up, +z right.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::car_body::{Follower, GLASS, HEADLIGHT, PAINT, Split, Surface, TAILLIGHT};
use crate::damage::{CREASE_HALF_WIDTH, CREASE_MIDDLE_X, CREASE_SIDE_X};
use crate::side_crease::{Ridge, SideBands, SideCreases};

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

/// One authored fold: a straight line on a sheet facing up, drawn in (x, z), and the height
/// of the metal on it (m), negative for a valley.
struct Line {
    /// The points of its sheet are at least this high.
    lowest: f32,
    from: Vec2,
    to: Vec2,
    height: f32,
}

const fn line(lowest: f32, from: [f32; 2], to: [f32; 2], height: f32) -> Line {
    Line {
        lowest,
        from: Vec2::from_array(from),
        to: Vec2::from_array(to),
        height,
    }
}

const HOOD: f32 = -0.08;
const BOOT: f32 = 0.1;
const ROOF: f32 = 0.5;

/// The authored folds of one body: straight lines on its hood, boot lid and roof.
pub struct CreaseSet {
    lines: &'static [Line],
}

/// The folds on top of the sedan (`assets/models/make_sedan.py`). On the roof they are all
/// ridges: a valley would let the lining just inside the skin show through.
pub const SEDAN_FOLDS: CreaseSet = CreaseSet {
    lines: &[
        // Hood: two long ridges from the front towards the windscreen.
        line(HOOD, [1.02, -0.5], [1.98, -0.3], 0.05),
        line(HOOD, [1.02, 0.5], [1.98, 0.3], 0.05),
        // Boot lid.
        line(BOOT, [-1.62, -0.42], [-2.12, -0.3], 0.04),
        line(BOOT, [-1.62, 0.42], [-2.12, 0.3], 0.04),
        line(BOOT, [-2.1, -0.55], [-1.7, -0.05], -0.035),
        line(BOOT, [-2.1, 0.55], [-1.72, 0.08], -0.035),
        // Roof: folds across it and along its edges.
        line(ROOF, [-0.35, -0.55], [-0.2, 0.55], 0.04),
        line(ROOF, [0.3, -0.5], [-0.9, -0.4], 0.035),
        line(ROOF, [0.3, 0.5], [-0.9, 0.4], 0.035),
    ],
};

/// The crossover's hood stands at 0.19 to 0.36 m, its roof at about 0.8 m (rails 0.85), and
/// no other sheet facing up is at either height within the lines' reach (the windscreen
/// and rear window are glass, which does not fold; the nose face lies beyond the hood).
const CROSSOVER_HOOD: f32 = 0.15;
const CROSSOVER_ROOF: f32 = 0.6;

/// The folds on top of the crossover (`assets/models/make_crossover.py`): the sedan's
/// pattern laid on its longer hood (x 1.15 to 2.12) and longer, flat roof (x about -2.05 to
/// 0.2, its rails at z beyond 0.6). It has no folds on its tailgate: that is a near-vertical
/// sheet (x -2.24 to -2.0 over a height of 0.9 m), and a fold here only rises along y, which
/// on a vertical sheet would slide points up their own wall instead of making a ridge. The
/// lines of the sedan's boot lid must not be used either: laid on the crossover they would
/// sit on its roof.
pub const CROSSOVER_FOLDS: CreaseSet = CreaseSet {
    lines: &[
        // Hood: two long ridges from the front towards the windscreen.
        line(CROSSOVER_HOOD, [1.0, -0.5], [2.04, -0.3], 0.05),
        line(CROSSOVER_HOOD, [1.0, 0.5], [2.04, 0.3], 0.05),
        // Roof: two folds across it and two along its edges, inside the rails.
        line(CROSSOVER_ROOF, [-0.5, -0.55], [-0.35, 0.55], 0.04),
        line(CROSSOVER_ROOF, [-1.45, -0.55], [-1.3, 0.55], 0.04),
        line(CROSSOVER_ROOF, [0.15, -0.48], [-1.7, -0.4], 0.035),
        line(CROSSOVER_ROOF, [0.15, 0.48], [-1.7, 0.4], 0.035),
    ],
};

/// Where `p` lies on a sheet whose points are at least `lowest` high, if it belongs to it.
fn on_sheet(lowest: f32, p: Vec3) -> Option<Vec2> {
    (p.y >= lowest).then(|| Vec2::new(p.x, p.z))
}

/// Splits the painted triangles of `surface` along the middle and both feet of every
/// crease, so that a fold is a straight chain of edges with flat slopes, whatever way the
/// body's grid runs. The new points lie on old edges, so the shape stays, the surface stays
/// closed, and the points that were there keep their places in the list. Besides the
/// lines of `folds` the crease of the buckled hood is cut.
pub fn cut(surface: &mut Surface, folds: &CreaseSet) {
    // Edges that a triangle of another look shares are left whole.
    let mut other = vec![false; surface.points.len()];
    for faces in surface.looks.iter().skip(PAINT + 1) {
        for &i in faces.triangles.iter().flatten() {
            other[i as usize] = true;
        }
    }
    for line in folds.lines {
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
                let (from, to) = (on_sheet(line.lowest, p)?, on_sheet(line.lowest, q)?);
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
        let (part, panel) = (faces.parts[face], faces.panels[face]);
        let mut add = |triangle| {
            faces.triangles.push(triangle);
            faces.parts.push(part);
            faces.panels.push(panel);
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
    sides: SideCreases,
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
    on_sheet(line.lowest, p).map_or(Vec3::ZERO, |at| Vec3::Y * height_at(line, at))
}

impl Creases {
    /// For the undamaged `surface`, with the authored `folds` (see `cut`) and the `bands`
    /// of its sides. Glass, lamps and the points that follow others are not folded by
    /// themselves.
    pub fn new(surface: &Surface, folds: &CreaseSet, bands: SideBands) -> Self {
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
        let folds = folds
            .lines
            .iter()
            .map(|line| Fold {
                points: rest
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| !stiff[i])
                    .filter_map(|(i, &p)| {
                        let by = offset(line, p);
                        (by != Vec3::ZERO).then_some((i, by))
                    })
                    .collect(),
            })
            .collect();
        // Only the skin rises on the sides: a dark face under it, raised by a ridge of its
        // own, would show through where a deep dent has pressed the two together.
        let still: Vec<bool> = stiff.iter().zip(&hidden).map(|(&a, &b)| a || b).collect();
        let sides = SideCreases::new(rest, &still, bands);
        Self { folds, sides, laid }
    }

    /// How many authored folds there are.
    #[cfg(test)]
    pub fn folds_count(&self) -> usize {
        self.folds.len()
    }

    /// Notes where a hit struck, for the folds of the sides (`SideCreases::hit`).
    pub fn hit(&mut self, contacts: &[Vec3], direction: Vec3, rest: &[Vec3]) {
        self.sides.hit(contacts, direction, rest);
    }

    /// The folded ridges of the sides.
    pub fn side_ridges(&self) -> impl Iterator<Item = Ridge> + '_ {
        self.sides.ridges()
    }

    /// Folds `points`, a copy of the body dented into `dented`, along the creases, each as
    /// far as the deepest dent on it (for the sides, near the place of its hit) asks for.
    pub fn fold(&mut self, dented: &[Vec3], rest: &[Vec3], points: &mut [Vec3]) {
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
        self.sides.fold(dented, rest, points);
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

    /// A grid of points on the roof and one on the hood.
    fn sheets() -> Vec<Vec3> {
        let mut points = Vec::new();
        for i in 0..=80 {
            for j in 0..=20 {
                let z = -0.6 + 0.06 * j as f32;
                points.push(Vec3::new(-1.0 + 0.02 * i as f32, 0.55, z));
                points.push(Vec3::new(1.0 + 0.0125 * i as f32, 0.15, z));
            }
        }
        points
    }

    fn folded(rest: &[Vec3], dented: &[Vec3]) -> Vec<Vec3> {
        let mut creases = Creases::new(
            &Surface {
                points: rest.to_vec(),
                looks: Default::default(),
                inner: Vec::new(),
                lining: Default::default(),
                followers: Vec::new(),
                hinges: Default::default(),
                splits: Vec::new(),
            },
            &SEDAN_FOLDS,
            SideBands::SEDAN,
        );
        let mut points = dented.to_vec();
        creases.fold(dented, rest, &mut points);
        points
    }

    /// `sheets` with the roof pushed down by `depth`.
    fn roof_hit(depth: f32) -> (Vec<Vec3>, Vec<Vec3>) {
        let rest = sheets();
        let dented = rest
            .iter()
            .map(|&p| if p.y > 0.5 { p - Vec3::Y * depth } else { p })
            .collect();
        (rest, dented)
    }

    #[test]
    fn an_undamaged_or_barely_touched_panel_stays_flat() {
        for depth in [0.0, 0.5 * SLACK] {
            let (rest, dented) = roof_hit(depth);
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
        cut(&mut surface, &SEDAN_FOLDS);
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
            assert_eq!(faces.triangles.len(), faces.panels.len());
        }
    }

    #[test]
    fn creases_deepen_with_the_dent_and_stay_on_the_damaged_panel() {
        let moved = |depth| {
            // Less deep than the roof stands over the other sheets.
            let (rest, dented) = roof_hit(depth);
            let points = folded(&rest, &dented);
            for ((p, d), from) in points.iter().zip(&dented).zip(&rest) {
                assert_eq!((p.x, p.z), (d.x, d.z));
                if from.y < 0.5 {
                    assert_eq!(p, d, "the hood folded in a roof hit");
                }
            }
            points
                .iter()
                .zip(&dented)
                .map(|(p, d)| p.distance(*d))
                .fold(0.0, f32::max)
        };
        let (small, large) = (moved(0.1), moved(0.2));
        assert!(small > 0.01 && large > small + 0.01, "{small} {large}");
        // Beyond a full fold they grow no more.
        assert!((moved(FULL) - moved(1.0)).abs() < 1e-5);
    }

    /// The sedan's lines as authored: (lowest, from, to, height).
    #[test]
    fn the_sedan_folds_are_the_authored_ones() {
        let all: Vec<_> = SEDAN_FOLDS
            .lines
            .iter()
            .map(|l| (l.lowest, l.from.to_array(), l.to.to_array(), l.height))
            .collect();
        let expected = [
            (-0.08, [1.02, -0.5], [1.98, -0.3], 0.05),
            (-0.08, [1.02, 0.5], [1.98, 0.3], 0.05),
            (0.1, [-1.62, -0.42], [-2.12, -0.3], 0.04),
            (0.1, [-1.62, 0.42], [-2.12, 0.3], 0.04),
            (0.1, [-2.1, -0.55], [-1.7, -0.05], -0.035),
            (0.1, [-2.1, 0.55], [-1.72, 0.08], -0.035),
            (0.5, [-0.35, -0.55], [-0.2, 0.55], 0.04),
            (0.5, [0.3, -0.5], [-0.9, -0.4], 0.035),
            (0.5, [0.3, 0.5], [-0.9, 0.4], 0.035),
        ];
        assert_eq!(all, expected);
    }

    /// Which points each line of the crossover moves on the loaded model.
    #[test]
    fn the_crossover_lines_land_on_its_hood_and_roof_only() {
        let crossover = crate::car_type::CarType::CROSSOVER;
        let model = crate::car_model::load(&crate::car_model::shipped_for(crossover), crossover)
            .expect("the crossover model loads");
        let surface = &model.surface;
        let creases = Creases::new(surface, &CROSSOVER_FOLDS, SideBands::CROSSOVER);
        assert_eq!(creases.folds_count(), CROSSOVER_FOLDS.lines.len());
        let mut moved = vec![false; surface.points.len()];
        for (line, fold) in CROSSOVER_FOLDS.lines.iter().zip(&creases.folds) {
            let hood = line.lowest < 0.3;
            assert!(fold.points.len() > 40, "{} points", fold.points.len());
            for &(i, by) in &fold.points {
                moved[i] = true;
                let p = surface.points[i];
                assert!(by.y.abs() <= line.height.abs() && by.x == 0.0 && by.z == 0.0);
                if hood {
                    assert!((1.0..2.1).contains(&p.x) && p.y < 0.4, "hood line: {p}");
                } else {
                    assert!((-1.9..0.35).contains(&p.x) && p.y > 0.7, "roof line: {p}");
                }
            }
        }
        // Nothing of the tailgate, the rear roof edge or the lower body.
        for (p, _) in surface.points.iter().zip(&moved).filter(|(_, m)| **m) {
            assert!(p.x > -1.9 && p.y > 0.15 && p.z.abs() < 0.7, "{p}");
        }
        // The sedan's boot lines would have landed on the crossover roof.
        let strays = SEDAN_FOLDS
            .lines
            .iter()
            .filter(|l| l.lowest == BOOT)
            .flat_map(|l| {
                surface
                    .points
                    .iter()
                    .filter(move |&&p| offset(l, p) != Vec3::ZERO)
            })
            .count();
        assert!(strays > 0, "the check is meaningless");
    }
}
