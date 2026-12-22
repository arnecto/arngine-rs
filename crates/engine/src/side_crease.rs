//! Folds of a crumpled car side (spec section 3.12): ridges that radiate from where the side
//! was hit, each with its own direction, length, height and width. A place keeps the
//! pattern made at its first hit, so later hits only deepen it or add another one. The
//! ridges have rounded profiles several cells wide, so they need no cuts in the body and
//! their shading stays smooth; the sharp edge of each is drawn per pixel by `car.wgsl`
//! from the same ridges (`ridges`). Car frame: +x forward, +y up, +z right; a place on a side
//! is (x, y).

use glam::{Vec2, Vec3};

use crate::debris::Rng;

/// The outer skin of the sides lies farther out than this (m).
const SKIN_Z: f32 = 0.7;
/// A contact this far from the centre line belongs to that side (m).
const CONTACT_Z: f32 = 0.3;
/// Hits closer than this to an earlier place belong to it (m).
const MERGE: f32 = 0.7;
/// The most places of one side; later hits elsewhere only deepen what is there.
const SITES: usize = 4;
/// Ridges towards one end of the car from one place.
const HALF_RAYS: usize = 3;
/// A dent this close to a place drives its folds (m).
const NEAR: f32 = 0.5;
/// The folds fade out over this much of the height above the sill and below the belt (m).
const SILL_FADE: f32 = 0.1;
const BELT_FADE: f32 = 0.08;
/// A dent below this leaves the metal flat, and one of `FULL` or more folds it completely
/// (m).
const SLACK: f32 = 0.03;
const FULL: f32 = 0.22;

/// Radius over which the top of a ridge is rounded (m): about a cell of the body.
const TOP: f32 = 0.016;

/// The heights of a car's side that bound its folds (m, car frame). The sill and the belt
/// line hold: the folds fade out towards them. A hit's place is taken between the two
/// `hit_heights`, where the doors and fenders are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideBands {
    pub sill: f32,
    pub belt: f32,
    pub hit_heights: [f32; 2],
}

impl SideBands {
    /// The sedan's.
    pub const SEDAN: Self = Self {
        sill: -0.4,
        belt: 0.15,
        hit_heights: [-0.26, -0.02],
    };

    /// The crossover's (`make_crossover.py`): the top of its sill cladding is at -0.445 and
    /// the base of its windows at 0.255 to 0.33. The hit heights lie at the same shares of
    /// the way from sill to belt as the sedan's (25 % and 69 %), rounded to 1 cm.
    pub const CROSSOVER: Self = Self {
        sill: -0.44,
        belt: 0.30,
        hit_heights: [-0.25, 0.07],
    };
}

impl Default for SideBands {
    fn default() -> Self {
        Self::SEDAN
    }
}

/// One ridge: a bent line leading away from the place of the hit.
#[derive(Clone, Copy, Default)]
struct Ray {
    path: [Vec2; 3],
    /// Height of the metal on it (m).
    height: f32,
    /// How far to each side it falls to nothing (m): the sheet drops to one side more
    /// steeply than to the other, as at a fold.
    widths: [f32; 2],
}

impl Ray {
    /// The height of the ridge at `at`: two flat flanks that meet in a narrow rounded
    /// top, rising from the start and dying away towards the end.
    fn height_at(&self, at: Vec2) -> f32 {
        let [start, bend, end] = self.path;
        let first = (bend - start).length();
        let length = first + (end - bend).length();
        let mut nearest = (f32::MAX, 0.0, 0);
        for (from, to, before) in [(start, bend, 0.0), (bend, end, first)] {
            let along = to - from;
            let t = ((at - from).dot(along) / along.length_squared()).clamp(0.0, 1.0);
            let offset = at - from - along * t;
            let beside = offset.length();
            if beside < nearest.0 {
                let flank = usize::from(along.perp_dot(offset) < 0.0);
                nearest = (beside, (before + along.length() * t) / length, flank);
            }
        }
        let (beside, t, flank) = nearest;
        let rounded = |d: f32| (d * d + TOP * TOP).sqrt();
        let width = self.widths[flank];
        let across = ((rounded(width) - rounded(beside)) / (rounded(width) - TOP)).max(0.0);
        let ends = smooth(t / 0.12) * smooth((1.0 - t) / 0.35);
        self.height * across * ends * (1.0 - 0.3 * t)
    }
}

/// 0 up to 0, 1 from 1 on, smooth in between.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A repeatable start of the random numbers for a place on a side.
fn seed(at: Vec2, side: f32) -> u64 {
    // Whole 5 cm cells, so that the last bits of a contact do not matter.
    let cell = |v: f32| u64::from((v * 20.0).round() as i32 as u32);
    (cell(at.x) << 33) ^ (cell(at.y) << 1) ^ u64::from(side > 0.0)
}

/// The ridges around a place hit at `at`, over a contact reaching `spread` to each side of
/// it. `toward` limits them to the front (1) or the rear (-1), for a hit on an end; 0 gives
/// both.
fn rays(at: Vec2, side: f32, spread: f32, toward: f32) -> [Ray; 2 * HALF_RAYS] {
    let mut rng = Rng(seed(at, side));
    let mut rays = [Ray::default(); 2 * HALF_RAYS];
    for (half, ahead) in [1.0, -1.0].into_iter().enumerate() {
        if toward * ahead < 0.0 {
            continue;
        }
        for k in 0..HALF_RAYS {
            // One slope from each of the bands, so that no two run together.
            let slope = -0.9 + (k as f32 + rng.range(0.05, 0.95)) * (1.8 / HALF_RAYS as f32);
            let direction = Vec2::new(ahead, slope).normalize();
            let across = direction.perp();
            // Not from one point, which would look like a star.
            let gap = rng.range(0.1, 0.24) + rng.unit() * spread.min(0.5);
            let start = at + direction * gap + across * rng.range(-0.04, 0.04);
            // Mostly short ones and a few long ones, which are also the higher ones.
            let long = rng.unit();
            let length = 0.45 + 0.85 * long * long;
            let bend = start
                + direction * (length * rng.range(0.35, 0.65))
                + across * (length * rng.range(-0.11, 0.11));
            let end = start + direction * length + across * (length * rng.range(-0.08, 0.08));
            let height = 0.022 + 0.018 * long + rng.range(0.0, 0.012);
            // Gentle enough for the shading to stay smooth over the top: no saw teeth.
            let steep = (height * 3.0).max(0.08);
            let gentle = steep * rng.range(1.5, 2.0);
            rays[half * HALF_RAYS + k] = Ray {
                path: [start, bend, end],
                height,
                widths: if rng.unit() < 0.5 {
                    [steep, gentle]
                } else {
                    [gentle, steep]
                },
            };
        }
    }
    rays
}

/// The most ridges there can be on one car.
pub(crate) const MAX_RIDGES: usize = 2 * SITES * 2 * HALF_RAYS;

/// A ridge as folded now, for drawing its sharp edge.
#[derive(Clone, Copy)]
pub(crate) struct Ridge {
    /// -1 on the left side of the car, 1 on the right.
    pub side: f32,
    pub path: [Vec2; 3],
    pub height: f32,
    pub widths: [f32; 2],
    /// How far it is folded, above 0 and up to 1.
    pub strength: f32,
}

/// One place where a side was hit.
#[derive(Default)]
struct Site {
    at: Vec2,
    /// How far its folds are folded, from 0 to 1; it never goes back.
    strength: f32,
    /// The points whose dent drives it.
    near: Vec<u32>,
    rays: [Ray; 2 * HALF_RAYS],
    /// The points it raises, each with its height when fully folded.
    raised: Vec<(u32, f32)>,
}

struct Side {
    /// -1 for the left side, 1 for the right.
    sign: f32,
    /// The points of its skin that can fold.
    points: Vec<u32>,
    /// The first `used` are taken.
    sites: [Site; SITES],
    used: usize,
}

/// The folds of both sides of one car body.
#[derive(Default)]
pub struct SideCreases {
    sides: Option<[Side; 2]>,
    bands: SideBands,
}

impl SideCreases {
    /// For the undamaged positions `rest`, leaving out the `stiff` points, with the folds
    /// held between the `bands`. All memory that later hits need is taken here.
    pub fn new(rest: &[Vec3], stiff: &[bool], bands: SideBands) -> Self {
        let sides = [-1.0, 1.0].map(|sign: f32| {
            let points: Vec<u32> = (0..)
                .zip(rest.iter().zip(stiff))
                .filter(|&(_, (p, &stiff))| !stiff && p.z * sign > SKIN_Z)
                .map(|(i, _)| i)
                .collect();
            let sites = std::array::from_fn(|_| Site {
                near: Vec::with_capacity(points.len()),
                raised: Vec::with_capacity(points.len()),
                ..Site::default()
            });
            Side {
                sign,
                points,
                sites,
                used: 0,
            }
        });
        Self {
            sides: Some(sides),
            bands,
        }
    }

    /// Notes a hit that pushes along `direction` (from the car into the obstacle) at the
    /// `contacts` on the car. It makes a new place on a side unless one is there already.
    pub fn hit(&mut self, contacts: &[Vec3], direction: Vec3, rest: &[Vec3]) {
        // The ground under or over the car folds no side.
        if direction.y.abs() > 0.7 {
            return;
        }
        let SideBands {
            sill,
            belt,
            hit_heights,
        } = self.bands;
        // From a hit on an end the folds run towards the other end.
        let toward = if direction.x.abs() > 0.7 {
            -direction.x.signum()
        } else {
            0.0
        };
        for side in self.sides.iter_mut().flatten() {
            let mut count = 0_u32;
            let mut sum = Vec2::ZERO;
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for p in contacts.iter().filter(|p| p.z * side.sign > CONTACT_Z) {
                count += 1;
                sum += Vec2::new(p.x, p.y);
                (low, high) = (low.min(p.x), high.max(p.x));
            }
            if count == 0 {
                continue;
            }
            let mut at = sum / count as f32;
            at.y = at.y.clamp(hit_heights[0], hit_heights[1]);
            let taken = &side.sites[..side.used];
            if side.used == SITES || taken.iter().any(|s| s.at.distance(at) < MERGE) {
                continue;
            }
            let spread = if toward == 0.0 {
                0.5 * (high - low)
            } else {
                0.0
            };
            let rays = rays(at, side.sign, spread, toward);
            let site = &mut side.sites[side.used];
            side.used += 1;
            site.at = at;
            site.rays = rays;
            site.strength = 0.0;
            site.near.clear();
            site.raised.clear();
            for &i in &side.points {
                let p = rest[i as usize];
                let on = Vec2::new(p.x, p.y);
                if on.distance(at) < NEAR + spread {
                    site.near.push(i);
                }
                let held = smooth((p.y - sill) / SILL_FADE) * smooth((belt - p.y) / BELT_FADE);
                // Where ridges meet, the higher one counts.
                let height = rays
                    .iter()
                    .filter(|ray| ray.height > 0.0)
                    .map(|ray| ray.height_at(on))
                    .fold(0.0, f32::max)
                    * held;
                if height > 0.0 {
                    site.raised.push((i, height));
                }
            }
        }
    }

    /// The ridges that are folded at all.
    pub fn ridges(&self) -> impl Iterator<Item = Ridge> + '_ {
        self.sides.iter().flatten().flat_map(|side| {
            side.sites[..side.used]
                .iter()
                .filter(|site| site.strength > 0.0)
                .flat_map(move |site| {
                    site.rays
                        .iter()
                        .filter(|ray| ray.height > 0.0)
                        .map(move |ray| Ridge {
                            side: side.sign,
                            path: ray.path,
                            height: ray.height,
                            widths: ray.widths,
                            strength: site.strength,
                        })
                })
        })
    }

    /// Raises the folds in `points`, a copy of the body dented into `dented`, each place as
    /// far as the deepest dent near it has asked for.
    pub fn fold(&mut self, dented: &[Vec3], rest: &[Vec3], points: &mut [Vec3]) {
        for side in self.sides.iter_mut().flatten() {
            for site in &mut side.sites[..side.used] {
                let deepest = site
                    .near
                    .iter()
                    .map(|&i| dented[i as usize].distance_squared(rest[i as usize]))
                    .fold(0.0, f32::max)
                    .sqrt();
                let strength = ((deepest - SLACK) / (FULL - SLACK)).clamp(0.0, 1.0);
                site.strength = site.strength.max(strength);
                if site.strength == 0.0 {
                    continue;
                }
                for &(i, height) in &site.raised {
                    let i = i as usize;
                    // Folds of different places do not add up.
                    let raised = (points[i].z - dented[i].z) * side.sign;
                    let height = height * site.strength;
                    if height > raised {
                        points[i].z = dented[i].z + side.sign * height;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: f32 = 0.04;
    const COLUMNS: usize = 101;
    const ROWS: usize = 16;

    /// The flat skin of both sides, the left one first.
    fn sides() -> Vec<Vec3> {
        let mut points = Vec::new();
        for z in [-0.89, 0.89] {
            for i in 0..COLUMNS {
                for j in 0..ROWS {
                    let (x, y) = (-2.0 + CELL * i as f32, -0.45 + CELL * j as f32);
                    points.push(Vec3::new(x, y, z));
                }
            }
        }
        points
    }

    /// Dents the right side around `x` by `depth` and notes the hit there.
    fn hit(creases: &mut SideCreases, rest: &[Vec3], dented: &mut [Vec3], x: f32, depth: f32) {
        for (p, from) in dented.iter_mut().zip(rest) {
            if from.z > 0.0 && (from.x - x).abs() < 0.4 {
                p.z = from.z - depth;
            }
        }
        let contacts = [Vec3::new(x - 0.3, -0.1, 0.9), Vec3::new(x + 0.3, -0.1, 0.9)];
        creases.hit(&contacts, Vec3::Z, rest);
    }

    fn creases(rest: &[Vec3]) -> SideCreases {
        SideCreases::new(rest, &vec![false; rest.len()], SideBands::SEDAN)
    }

    /// How far each point stands out of the dented body after one hit at `x`.
    fn pattern(x: f32) -> Vec<f32> {
        let rest = sides();
        let mut creases = creases(&rest);
        let mut dented = rest.clone();
        hit(&mut creases, &rest, &mut dented, x, 0.2);
        let mut points = dented.clone();
        creases.fold(&dented, &rest, &mut points);
        points
            .iter()
            .zip(&dented)
            .map(|(p, d)| {
                assert_eq!((p.x, p.y), (d.x, d.y));
                (p.z - d.z) * d.z.signum()
            })
            .collect()
    }

    #[test]
    fn the_folds_lead_away_from_the_place_of_the_hit() {
        for (x, side) in [(0.4, 1.0), (-0.7, 1.0), (0.4, -1.0)] {
            let at = Vec2::new(x, -0.1);
            let rays = rays(at, side, 0.0, 0.0);
            let mut slopes = Vec::new();
            for ray in rays {
                let [start, bend, end] = ray.path;
                assert!(start.distance(at) < 0.3, "{start} {at}");
                assert!(end.distance(at) > start.distance(at) + 0.3);
                // The first stretch, run back, passes close by the place.
                let along = (bend - start).normalize();
                assert!(along.perp_dot(at - start).abs() < 0.09);
                slopes.push(along.y / along.x.abs());
            }
            // Different lengths, heights and angles.
            for (i, a) in rays.iter().enumerate() {
                for (j, b) in rays.iter().enumerate().skip(i + 1) {
                    assert!(a.height != b.height && a.path[2] != b.path[2]);
                    assert!(i / HALF_RAYS != j / HALF_RAYS || slopes[i] < slopes[j] + 0.3);
                }
            }
        }
    }

    #[test]
    fn hits_at_different_places_fold_differently_and_only_their_side() {
        let (front, rear) = (pattern(0.4), pattern(-0.7));
        let left = front.len() / 2;
        for pattern in [&front, &rear] {
            assert!(pattern[..left].iter().all(|&h| h == 0.0), "the left folded");
            assert!(pattern.iter().all(|&h| (0.0..0.07).contains(&h)));
        }
        // The folds of each lie around its own place.
        let centre = |pattern: &[f32]| {
            let rest = sides();
            let (sum, weight) = rest
                .iter()
                .zip(pattern)
                .fold((0.0, 0.0), |(s, w), (p, h)| (s + p.x * h, w + h));
            sum / weight
        };
        assert!((centre(&front) - 0.4).abs() < 0.45, "{}", centre(&front));
        assert!((centre(&rear) + 0.7).abs() < 0.45, "{}", centre(&rear));
        // Not merely shifted copies of each other.
        let columns = (1.1 / CELL).round() as usize * ROWS;
        let differ = (left + columns..front.len())
            .filter(|&i| (front[i] - rear[i - columns]).abs() > 0.005)
            .count();
        assert!(differ > 50, "{differ}");
    }

    #[test]
    fn neighbouring_points_differ_little() {
        for x in [0.4, -0.7, 1.3] {
            let pattern = pattern(x);
            for (i, &h) in pattern.iter().enumerate() {
                let up = (i % ROWS + 1 < ROWS).then(|| pattern[i + 1]);
                let along = pattern.get(i + ROWS).copied();
                for other in [up, along].into_iter().flatten() {
                    assert!((other - h).abs() < 0.8 * CELL, "{h} {other}");
                }
            }
        }
    }

    #[test]
    fn a_later_hit_elsewhere_keeps_the_earlier_folds() {
        let rest = sides();
        let mut creases = creases(&rest);
        let mut dented = rest.clone();
        let folded = |creases: &mut SideCreases, dented: &mut Vec<Vec3>, x, depth| {
            hit(creases, &rest, dented, x, depth);
            let mut points = dented.clone();
            creases.fold(dented, &rest, &mut points);
            points
                .iter()
                .zip(dented.iter())
                .map(|(p, d)| (p.z - d.z).abs())
                .collect::<Vec<f32>>()
        };
        let first = folded(&mut creases, &mut dented, 0.4, 0.12);
        let drawn = creases.ridges().count();
        assert!(drawn > 0 && creases.ridges().all(|r| r.side == 1.0));
        let second = folded(&mut creases, &mut dented, -0.9, 0.2);
        assert!(first.iter().zip(&second).all(|(a, b)| *b >= a - 1e-6));
        assert!(first != second);
        // The new place adds ridges of its own to draw, within the room for them.
        assert!(creases.ridges().count() > drawn && creases.ridges().count() <= MAX_RIDGES);
        // The same place again adds no pattern, it only deepens.
        let third = folded(&mut creases, &mut dented, 0.5, 0.2);
        for (b, c) in second.iter().zip(&third) {
            assert!(*c >= b - 1e-6 && (*b == 0.0) == (*c == 0.0) || *b == 0.0);
        }
    }

    #[test]
    fn a_barely_touched_side_or_a_hit_from_the_ground_stays_flat() {
        let rest = sides();
        let mut creases = creases(&rest);
        let mut dented = rest.clone();
        hit(&mut creases, &rest, &mut dented, 0.4, 0.5 * SLACK);
        creases.hit(&[Vec3::new(-1.0, -0.4, 0.8)], Vec3::NEG_Y, &rest);
        let mut points = dented.clone();
        creases.fold(&dented, &rest, &mut points);
        assert_eq!(points, dented);
    }

    #[test]
    fn the_bands_of_the_sedan_are_unchanged_and_those_of_the_crossover_lie_alike() {
        assert_eq!(
            SideBands::SEDAN,
            SideBands {
                sill: -0.4,
                belt: 0.15,
                hit_heights: [-0.26, -0.02],
            }
        );
        assert_eq!(SideBands::default(), SideBands::SEDAN);
        let share = |b: SideBands, h: f32| (h - b.sill) / (b.belt - b.sill);
        for b in [SideBands::SEDAN, SideBands::CROSSOVER] {
            assert!(b.sill < b.hit_heights[0] && b.hit_heights[0] < b.hit_heights[1]);
            assert!(b.hit_heights[1] < b.belt);
        }
        for k in 0..2 {
            let (a, b) = (SideBands::SEDAN, SideBands::CROSSOVER);
            let (a, b) = (share(a, a.hit_heights[k]), share(b, b.hit_heights[k]));
            assert!((a - b).abs() < 0.02, "{a} {b}");
        }
    }
}
