//! Breaking glass and lamps (spec section 3.12): which triangles of the body surface make
//! up each window pane and lamp, and when one cracks or breaks. Purely what the car looks
//! like: nothing here affects the simulation or its hash. No window or GPU dependency.

use glam::Vec3;

use crate::car_body::{GLASS, HEADLIGHT, LOOK_COUNT, PartKind, Surface, TAILLIGHT};
use crate::car_params::BreakageParams;

/// Marks a triangle that belongs to no pane or lamp.
const NONE: u16 = u16::MAX;
/// A smaller piece of glass (m^2) is a lens of the headlight next to it, not a window.
const SMALLEST_WINDOW: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneKind {
    Window,
    Headlight,
    TailLamp,
}

/// Windows go from intact over cracked to broken; lamps break at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaneState {
    Intact,
    Cracked,
    Broken,
}

/// One window or lamp.
pub struct Pane {
    pub kind: PaneKind,
    /// The detachable part it goes with.
    pub part: Option<PartKind>,
    pub state: PaneState,
    /// Its triangles, as surface point indices.
    pub triangles: Vec<[u32; 3]>,
    /// The points of the triangles, each once.
    points: Vec<u32>,
    /// Area in m^2, undamaged.
    pub area: f32,
    /// Where the cracks start (undamaged position) and two directions in the pane.
    origin: Vec3,
    tangents: [Vec3; 2],
    /// The hit that cracked it.
    cracked_by: u32,
}

impl Pane {
    /// Position in the plane of the pane, in metres from where the cracks start, of the
    /// point whose undamaged position is `rest`.
    pub fn plane_position(&self, rest: Vec3) -> [f32; 2] {
        self.tangents.map(|t| (rest - self.origin).dot(t))
    }
}

/// One step's crushing, as seen by the glass.
pub struct Impact<'a> {
    /// Contact points on the car, in its frame.
    pub contacts: &'a [Vec3],
    /// Speed towards the obstacle when the hit began, in m/s.
    pub speed: f32,
    /// Tells hits apart: a later hit breaks what an earlier one cracked.
    pub hit: u32,
}

/// The windows and lamps of one car.
pub struct Breakage {
    panes: Vec<Pane>,
    /// For each look, the pane of each of its triangles.
    of_triangle: [Vec<u16>; LOOK_COUNT],
    version: u64,
}

fn root(parents: &mut [u32], mut i: u32) -> u32 {
    while parents[i as usize] != i {
        parents[i as usize] = parents[parents[i as usize] as usize];
        i = parents[i as usize];
    }
    i
}

fn area_normal(points: &[Vec3], triangle: [u32; 3]) -> Vec3 {
    let [a, b, c] = triangle.map(|i| points[i as usize]);
    (b - a).cross(c - a) * 0.5
}

/// A group of triangles that will become a pane: (look, triangle index, corners).
type Group = Vec<(usize, usize, [u32; 3])>;
/// What tells lamps apart: the kind, the part and whether it is on the right side.
type LampKey = (PaneKind, Option<PartKind>, bool);

impl Breakage {
    pub fn new(surface: &Surface) -> Self {
        // Windows: connected pieces of glass, separately for each part.
        let glass = &surface.looks[GLASS];
        let mut parents: Vec<u32> = (0..surface.points.len() as u32).collect();
        for &[a, b, c] in &glass.triangles {
            for other in [b, c] {
                let (x, y) = (root(&mut parents, a), root(&mut parents, other));
                parents[x as usize] = y;
            }
        }
        let mut pieces: Vec<((u32, Option<PartKind>), Group)> = Vec::new();
        for (index, (&triangle, &part)) in glass.triangles.iter().zip(&glass.parts).enumerate() {
            let key = (root(&mut parents, triangle[0]), part);
            let entry = (GLASS, index, triangle);
            match pieces.iter_mut().find(|(k, _)| *k == key) {
                Some((_, group)) => group.push(entry),
                None => pieces.push((key, vec![entry])),
            }
        }
        let area = |group: &Group| -> f32 {
            group
                .iter()
                .map(|&(_, _, t)| area_normal(&surface.points, t).length())
                .sum()
        };
        let mut groups: Vec<(PaneKind, Option<PartKind>, Group)> = Vec::new();
        let mut lenses: Group = Vec::new();
        for ((_, part), group) in pieces {
            if area(&group) < SMALLEST_WINDOW {
                lenses.extend(group);
            } else {
                groups.push((PaneKind::Window, part, group));
            }
        }
        // Lamps: all pieces of one colour on one side of one part.
        let mut lamps: Vec<(LampKey, Group)> = Vec::new();
        let right = |t: [u32; 3]| surface.points[t[0] as usize].z > 0.0;
        let mut add = |kind, part, entry: (usize, usize, [u32; 3])| {
            let key = (kind, part, right(entry.2));
            match lamps.iter_mut().find(|(k, _)| *k == key) {
                Some((_, group)) => group.push(entry),
                None => lamps.push((key, vec![entry])),
            }
        };
        for (look, kind) in [
            (HEADLIGHT, PaneKind::Headlight),
            (TAILLIGHT, PaneKind::TailLamp),
        ] {
            let faces = &surface.looks[look];
            for (index, (&triangle, &part)) in faces.triangles.iter().zip(&faces.parts).enumerate()
            {
                add(kind, part, (look, index, triangle));
            }
        }
        for entry in lenses {
            add(PaneKind::Headlight, glass.parts[entry.1], entry);
        }
        groups.extend(
            lamps
                .into_iter()
                .map(|((kind, part, _), group)| (kind, part, group)),
        );

        let mut of_triangle: [Vec<u16>; LOOK_COUNT] =
            std::array::from_fn(|look| vec![NONE; surface.looks[look].triangles.len()]);
        let panes = groups
            .into_iter()
            .enumerate()
            .map(|(id, (kind, part, group))| {
                let mut normal = Vec3::ZERO;
                let mut points = Vec::new();
                for &(look, index, triangle) in &group {
                    of_triangle[look][index] = id as u16;
                    normal += area_normal(&surface.points, triangle);
                    points.extend(triangle);
                }
                points.sort_unstable();
                points.dedup();
                let centre = points
                    .iter()
                    .map(|&i| surface.points[i as usize])
                    .sum::<Vec3>()
                    / points.len().max(1) as f32;
                let (first, second) = normal.normalize_or(Vec3::Y).any_orthonormal_pair();
                Pane {
                    kind,
                    part,
                    state: PaneState::Intact,
                    area: area(&group),
                    triangles: group.into_iter().map(|(_, _, t)| t).collect(),
                    points,
                    origin: centre,
                    tangents: [first, second],
                    cracked_by: 0,
                }
            })
            .collect();
        Self {
            panes,
            of_triangle,
            version: 0,
        }
    }

    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    /// The pane that triangle `index` of `look` belongs to.
    pub fn pane_of(&self, look: usize, index: usize) -> Option<&Pane> {
        let id = *self.of_triangle.get(look)?.get(index)?;
        self.panes.get(usize::from(id))
    }

    /// Counts the changes of any pane's state; 0 means everything is intact.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether some window is gone, so that the inside shows.
    pub fn any_window_broken(&self) -> bool {
        self.panes
            .iter()
            .any(|p| p.kind == PaneKind::Window && p.state == PaneState::Broken)
    }

    /// Cracks and breaks panes after a step that dented the body. `rest` are the
    /// undamaged positions of `surface.points`; panes of the parts for which `gone` is
    /// true are no longer on the car and are left as they are. Every change is passed to
    /// `changed`.
    pub fn update(
        &mut self,
        surface: &Surface,
        rest: &[Vec3],
        impact: &Impact<'_>,
        params: &BreakageParams,
        gone: impl Fn(PartKind) -> bool,
        mut changed: impl FnMut(&Pane),
    ) {
        for pane in &mut self.panes {
            if pane.state == PaneState::Broken || pane.part.is_some_and(&gone) {
                continue;
            }
            let window = pane.kind == PaneKind::Window;
            let reach = if window {
                params.glass_reach_m
            } else {
                params.lamp_reach_m
            };
            let mut strain = 0.0_f32;
            let mut nearest = (f32::MAX, pane.points.first().copied().unwrap_or(0));
            for &index in &pane.points {
                let point = surface.points[index as usize];
                strain = strain.max(point.distance(rest[index as usize]));
                for contact in impact.contacts {
                    let distance = contact.distance_squared(point);
                    if distance < nearest.0 {
                        nearest = (distance, index);
                    }
                }
            }
            // The hit is felt less the further away it is.
            let felt = impact.speed * (1.0 - nearest.0.sqrt() / reach).max(0.0);
            let next = if !window {
                if felt >= params.lamp_break_speed_mps || strain >= params.lamp_break_strain_m {
                    PaneState::Broken
                } else {
                    PaneState::Intact
                }
            } else if felt >= params.glass_shatter_speed_mps
                || strain >= params.glass_shatter_strain_m
                || (pane.state == PaneState::Cracked
                    && pane.cracked_by != impact.hit
                    && felt >= params.glass_crack_speed_mps)
            {
                PaneState::Broken
            } else if felt >= params.glass_crack_speed_mps || strain >= params.glass_crack_strain_m
            {
                PaneState::Cracked
            } else {
                PaneState::Intact
            };
            if next <= pane.state {
                continue;
            }
            if next == PaneState::Cracked {
                pane.cracked_by = impact.hit;
                pane.origin = rest[nearest.1 as usize];
            }
            pane.state = next;
            self.version += 1;
            changed(pane);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_model;

    #[test]
    fn the_model_has_six_windows_and_two_quarter_lights_and_its_lamps() {
        let surface = car_model::load(&car_model::shipped())
            .expect("loads")
            .surface;
        let breakage = Breakage::new(&surface);
        let count = |kind| breakage.panes().iter().filter(|p| p.kind == kind).count();
        assert_eq!(count(PaneKind::Window), 8);
        assert_eq!(count(PaneKind::Headlight), 2);
        // Two on the rear bumper and two on the boot lid.
        assert_eq!(count(PaneKind::TailLamp), 4);
        let doors = breakage
            .panes()
            .iter()
            .filter(|p| p.kind == PaneKind::Window && p.part.is_some())
            .count();
        assert_eq!(doors, 6);
    }
}
