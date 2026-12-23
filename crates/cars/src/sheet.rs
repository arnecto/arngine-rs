//! The front panels' sheet as edges (step D1 of `docs/PLAN_PANEL_CAGE.md`, spec section
//! 3.12, "Front panels"): per front panel, the edges of its paint triangles, without those
//! between two panels and those touching glass or a lamp, with their undamaged lengths. They
//! are built from the same paint triangles as the neighbour lists of `PaintTopology`.
//!
//! The edges measure how far the drawn sheet is stretched (the test
//! `front_sheet_keeps_its_edge_lengths`). A stretch-limiting relaxation over them was tried
//! in D1 and left out (see `docs/JOURNAL.md`, 2026-12-21): the dents put the points that
//! must stay where they are further apart than the sheet is long, so the limits are the
//! target of D2 (panel cages). Car frame: +x forward, +y up, +z right.

use glam::Vec3;

use crate::car_body::{GLASS, HEADLIGHT, PAINT, Surface, TAILLIGHT};
use crate::panels::{self, Panel};

/// One end of an edge, as seen from the other end.
#[derive(Clone, Copy, Debug)]
struct Edge {
    /// The slot of the other end.
    other: u32,
    /// Undamaged length (m).
    rest: f32,
    /// The panel whose triangles the edge belongs to.
    panel: Panel,
}

/// The edges of the front panels of one undamaged body.
pub struct SheetTopology {
    /// The surface points that are ends of front panel edges, rising; their place here is
    /// their slot.
    points: Vec<u32>,
    /// The panel that keeps each slot's point (which may be a panel that is not at the
    /// front, on a border).
    owner: Vec<Panel>,
    /// The edges at each slot: those of slot `i` are `edges[starts[i]..starts[i + 1]]`.
    starts: Vec<u32>,
    edges: Vec<Edge>,
}

impl SheetTopology {
    /// The edges of the front panels of `surface` (undamaged): the edges of their paint
    /// triangles, without those between two panels and those touching glass or a lamp.
    pub fn new(surface: &Surface) -> Self {
        let count = surface.points.len();
        let faces = &surface.looks[PAINT];
        let owner_of = panels::owners(count, faces.triangles.iter().zip(&faces.panels));
        let mut stiff = vec![false; count];
        for look in [GLASS, HEADLIGHT, TAILLIGHT] {
            for &i in surface.looks[look].triangles.iter().flatten() {
                stiff[i as usize] = true;
            }
        }
        // Every side of every front paint triangle, with its panel; an edge is kept if all
        // the triangles on it are of the same panel.
        let mut sides: Vec<(u32, u32, Panel)> = faces
            .triangles
            .iter()
            .zip(&faces.panels)
            .flat_map(|(&[a, b, c], &panel)| {
                [(a, b), (b, c), (c, a)].map(|(p, q)| (p.min(q), p.max(q), panel))
            })
            .collect();
        sides.sort_unstable();
        let mut kept: Vec<(u32, u32, Panel)> = Vec::new();
        let mut at = 0;
        while at < sides.len() {
            let (a, b, panel) = sides[at];
            let mut end = at + 1;
            let mut one_panel = true;
            while end < sides.len() && (sides[end].0, sides[end].1) == (a, b) {
                one_panel &= sides[end].2 == panel;
                end += 1;
            }
            if one_panel && panel.is_front() && !stiff[a as usize] && !stiff[b as usize] {
                kept.push((a, b, panel));
            }
            at = end;
        }
        let mut slot = vec![u32::MAX; count];
        for &(a, b, _) in &kept {
            slot[a as usize] = 0;
            slot[b as usize] = 0;
        }
        let mut points = Vec::new();
        for (i, s) in slot.iter_mut().enumerate() {
            if *s == 0 {
                *s = points.len() as u32;
                points.push(i as u32);
            }
        }
        let mut degree = vec![0_u32; points.len() + 1];
        for &(a, b, _) in &kept {
            degree[slot[a as usize] as usize] += 1;
            degree[slot[b as usize] as usize] += 1;
        }
        let mut starts = Vec::with_capacity(points.len() + 1);
        let mut total = 0;
        for &d in &degree[..points.len()] {
            starts.push(total);
            total += d;
        }
        starts.push(total);
        let mut filled = vec![0_u32; points.len()];
        let placeholder = Edge {
            other: u32::MAX,
            rest: 0.0,
            panel: Panel::FrontEnd,
        };
        let mut edges = vec![placeholder; total as usize];
        let rest = &surface.points;
        for &(a, b, panel) in &kept {
            let (sa, sb) = (slot[a as usize], slot[b as usize]);
            let length = rest[a as usize].distance(rest[b as usize]);
            for (from, to) in [(sa, sb), (sb, sa)] {
                let at = (starts[from as usize] + filled[from as usize]) as usize;
                edges[at] = Edge {
                    other: to,
                    rest: length,
                    panel,
                };
                filled[from as usize] += 1;
            }
        }
        let owner = points
            .iter()
            .map(|&i| owner_of[i as usize].unwrap_or(Panel::FrontEnd))
            .collect();
        Self {
            points,
            owner,
            starts,
            edges,
        }
    }

    /// The edges at a sheet point, by its slot.
    fn edges_of(&self, slot: usize) -> &[Edge] {
        &self.edges[self.starts[slot] as usize..self.starts[slot + 1] as usize]
    }

    /// The edges inside the front panels, each once, as surface point indices with the
    /// undamaged length: both ends kept by the edge's panel (not a border point of another).
    pub fn inner_edges(&self) -> impl Iterator<Item = (usize, usize, f32)> + '_ {
        (0..self.points.len()).flat_map(move |slot| {
            self.edges_of(slot)
                .iter()
                .filter(move |e| {
                    (e.other as usize) > slot
                        && self.owner[slot] == e.panel
                        && self.owner[e.other as usize] == e.panel
                })
                .map(move |e| {
                    (
                        self.points[slot] as usize,
                        self.points[e.other as usize] as usize,
                        e.rest,
                    )
                })
        })
    }

    /// Per edge of `inner_edges`, its length in `points` (the same body, dented) over its
    /// undamaged length, less 1: above 0 where the sheet is stretched.
    pub fn strains<'a>(&'a self, points: &'a [Vec3]) -> impl Iterator<Item = f32> + 'a {
        self.inner_edges()
            .map(|(a, b, rest)| points[a].distance(points[b]) / rest - 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_body::{Faces, LOOK_COUNT, PART_COUNT};

    /// A flat square sheet, `n` x `n` points `cell` apart, the left half of the hood and the
    /// right half of the left fender, with a glass triangle at one corner.
    fn flat(n: usize, cell: f32) -> Surface {
        let points: Vec<Vec3> = (0..n)
            .flat_map(|i| (0..n).map(move |k| Vec3::new(cell * i as f32, 0.4, cell * k as f32)))
            .collect();
        let at = |i: usize, k: usize| (i * n + k) as u32;
        let mut looks: [Faces; LOOK_COUNT] = Default::default();
        for i in 0..n - 1 {
            for k in 0..n - 1 {
                let panel = if k < n / 2 {
                    Panel::Hood
                } else {
                    Panel::FenderFL
                };
                for t in [
                    [at(i, k), at(i, k + 1), at(i + 1, k + 1)],
                    [at(i, k), at(i + 1, k + 1), at(i + 1, k)],
                ] {
                    let look = if (i, k) == (0, 0) { GLASS } else { PAINT };
                    looks[look].triangles.push(t);
                    looks[look].parts.push(None);
                    looks[look].panels.push(panel);
                }
            }
        }
        Surface {
            points,
            looks,
            inner: Vec::new(),
            lining: Default::default(),
            followers: Vec::new(),
            hinges: [None; PART_COUNT],
            splits: Vec::new(),
        }
    }

    #[test]
    fn edges_stay_inside_one_panel_away_from_glass() {
        let n = 9;
        let surface = flat(n, 0.04);
        let sheet = SheetTopology::new(&surface);
        let column = |i: usize| i % n;
        let edges: Vec<_> = sheet.inner_edges().collect();
        assert!(!edges.is_empty());
        for &(a, b, rest) in &edges {
            assert!((rest - surface.points[a].distance(surface.points[b])).abs() < 1e-6);
            // The fender keeps the seam at column n / 2, so no hood edge reaches it.
            let (low, high) = (column(a).min(column(b)), column(a).max(column(b)));
            assert!(high < n / 2 || low >= n / 2, "{a} {b}");
            // Not at the glass corner.
            for i in [a, b] {
                assert!(![0, 1, n, n + 1].contains(&i), "{i}");
            }
        }
        // The seam itself lies between two panels, and the fender keeps its points.
        assert!(
            edges
                .iter()
                .all(|&(a, b, _)| column(a) != n / 2 || column(b) != n / 2)
        );
        assert!(
            edges
                .iter()
                .any(|&(a, b, _)| column(a).min(column(b)) == n / 2)
        );
        assert!(sheet.strains(&surface.points).all(|s| s.abs() < 1e-6));
        // A stretched edge reads as stretched.
        let mut pulled = surface.points.clone();
        pulled[at_middle(n)].x += 0.02;
        assert!(sheet.strains(&pulled).any(|s| s > 0.2));
    }

    fn at_middle(n: usize) -> usize {
        (n / 2) * n + n / 4
    }
}
