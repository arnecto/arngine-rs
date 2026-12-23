//! Paint damage of the car (spec section 3.12): scuffs, scratch lines and chipped paint
//! where the body is hit or scraped. A field over the points of the paint, kept by
//! `CarSim` and drawn by `car.wgsl`; looks only, so it is never read by the physics and is
//! not part of the hash. Everything is made per point here; the shader turns the amounts
//! into lines and patches with noise fixed to the undamaged position, so the pattern sits
//! on the paint and is the same on every frame and every run.
//!
//! Three amounts per point, each from 0 to `MAX_WEAR`:
//! - scuff: the clear coat is dulled and lighter (taps, pressing, dents, folds);
//! - scratch: fine lines along the slide (grazing and sliding contact), with the direction
//!   across the lines (`across`);
//! - chip: patches of bare metal with a rim of dark primer (hard pressing, sharp folds,
//!   long scraping, the edges of parts that came off).
//!
//! Sources: a crushing step (by the depth and the sharpness of the bend of the dented
//! surface, scaled by the closing speed of the hit), contact with the ground or an obstacle
//! (by how fast the paint is pressed into it and how far it slides along it, only where
//! the paint is within `TOUCH_M` of the box), and a part coming loose or off (its edge).
//! Parts that are loose or off keep their values; only their own contact with the scene
//! changes them then.
//!
//! All memory is taken when the car is built; a step allocates nothing.

use std::sync::Arc;

use glam::Vec3;

use crate::car_body::{PAINT, PART_COUNT, PartKind, Surface};
use crate::damage::ObstacleShape;
use crate::parts::{Part, PartState};
use engine::module::time::DT;

/// Largest value of each amount (also the range of the packed values).
pub const MAX_WEAR: f32 = 2.0;

/// Paint within this distance of a box touches it (m). The dents leave the paint up to
/// 5 mm off an obstacle's surface.
const TOUCH_M: f32 = 0.03;
/// Slower pressing or sliding (m/s) leaves nothing, so a car resting against something,
/// or on it, does not wear.
const PRESS_MIN_MPS: f32 = 0.5;
const SLIDE_MIN_MPS: f32 = 0.3;
/// Scuff per metre the paint is pressed into a box and per metre it slides along one.
const PRESS_SCUFF_PER_M: f32 = 2.0;
const SLIDE_SCUFF_PER_M: f32 = 0.35;
/// Scratch per metre of sliding.
const SLIDE_SCRATCH_PER_M: f32 = 0.6;
/// Chips from pressing: per (m/s)^2 of closing speed above `CHIP_MIN_MPS`, per second.
const CHIP_MIN_MPS: f32 = 4.0;
const PRESS_CHIP: f32 = 0.2;
/// Chips from sliding on paint that is already scratched through: per metre, per unit of
/// scratch above 1.
const WEAR_THROUGH_PER_M: f32 = 0.25;

/// A hit closing at `HIT_SPEED_LOW` m/s marks nothing by its dents, from `HIT_SPEED_FULL`
/// on fully.
const HIT_SPEED_LOW: f32 = 3.0;
const HIT_SPEED_FULL: f32 = 14.0;
/// The bend of the dented sheet at a point (rad, roughly): chips start at `FOLD_LOW` and
/// reach `FOLD_CHIP` at `FOLD_HIGH`; the scuff of a fold is `FOLD_SCUFF`.
const FOLD_LOW: f32 = 0.18;
const FOLD_HIGH: f32 = 0.7;
const FOLD_CHIP: f32 = 1.0;
const FOLD_SCUFF: f32 = 0.45;
/// Scuff of a dent by its depth: none at `DEEP_LOW` m, `DEEP_SCUFF` from `DEEP_HIGH` m.
const DEEP_LOW: f32 = 0.03;
const DEEP_HIGH: f32 = 0.3;
const DEEP_SCUFF: f32 = 0.25;
/// The bend is measured over the distance to the neighbouring points, at least this (m):
/// points made by cutting an edge can lie very close to another.
const MIN_SPACING_M: f32 = 0.025;

/// The edge of a part that came off (and, less, of one that hangs), and the ring of points
/// next to it (as a share).
const EDGE_CHIP_OFF: f32 = 0.9;
const EDGE_SCUFF_OFF: f32 = 0.8;
const EDGE_CHIP_LOOSE: f32 = 0.3;
const EDGE_SCUFF_LOOSE: f32 = 0.4;
const EDGE_RING: f32 = 0.6;

/// The direction across scratches has no sign; new ones are turned to this side first, so
/// that neighbouring points agree.
const AXIS_SIDE: Vec3 = Vec3::new(0.267, 0.802, 0.535);

/// What does not change with the damage, so a reset can keep it.
pub struct PaintTopology {
    /// The points of the paint's triangles, in order.
    paint: Vec<u32>,
    /// The paint points next to each point, over the paint's triangles: those of point `i`
    /// are `neighbours[starts[i]..starts[i + 1]]`.
    starts: Vec<u32>,
    neighbours: Vec<u32>,
    /// Mean undamaged distance to the neighbours, at least `MIN_SPACING_M`.
    spacing: Vec<f32>,
    /// The part whose triangles alone use each point.
    owner: Vec<Option<PartKind>>,
    /// Per part: the paint points of its triangles, and the points along its edge (shared
    /// with the body, or on the border of its triangles) with the ring next to them.
    part_paint: [Vec<u32>; PART_COUNT],
    edges: [Vec<u32>; PART_COUNT],
    edge_ring: [Vec<u32>; PART_COUNT],
}

impl PaintTopology {
    pub fn new(surface: &Surface) -> Self {
        let count = surface.points.len();
        let faces = &surface.looks[PAINT];
        let mut used = vec![false; count];
        for triangle in &faces.triangles {
            for &i in triangle {
                used[i as usize] = true;
            }
        }
        let paint: Vec<u32> = (0..count as u32).filter(|&i| used[i as usize]).collect();

        // Neighbours: two per corner, counted first, then filled and made unique per point.
        let mut degree = vec![0_u32; count + 1];
        for triangle in &faces.triangles {
            for &i in triangle {
                degree[i as usize] += 2;
            }
        }
        let mut starts = Vec::with_capacity(count + 1);
        let mut total = 0;
        for &d in &degree[..count] {
            starts.push(total);
            total += d;
        }
        starts.push(total);
        let mut filled = vec![0_u32; count];
        let mut neighbours = vec![u32::MAX; total as usize];
        for &[a, b, c] in &faces.triangles {
            for (p, q, r) in [(a, b, c), (b, c, a), (c, a, b)] {
                let at = (starts[p as usize] + filled[p as usize]) as usize;
                neighbours[at] = q;
                neighbours[at + 1] = r;
                filled[p as usize] += 2;
            }
        }
        // Unique per point, packed to the front of each list.
        let mut packed = Vec::with_capacity(neighbours.len() / 2);
        let mut packed_starts = Vec::with_capacity(count + 1);
        for i in 0..count {
            packed_starts.push(packed.len() as u32);
            let list = &mut neighbours[starts[i] as usize..starts[i + 1] as usize];
            list.sort_unstable();
            let mut last = u32::MAX;
            for &n in list.iter() {
                if n != last {
                    packed.push(n);
                    last = n;
                }
            }
        }
        packed_starts.push(packed.len() as u32);
        let (starts, neighbours) = (packed_starts, packed);
        let spacing = (0..count)
            .map(|i| {
                let list = &neighbours[starts[i] as usize..starts[i + 1] as usize];
                let sum: f32 = list
                    .iter()
                    .map(|&n| surface.points[n as usize].distance(surface.points[i]))
                    .sum();
                (sum / list.len().max(1) as f32).max(MIN_SPACING_M)
            })
            .collect();

        let owner = surface.interior_points();
        let part_paint = PartKind::ALL.map(|kind| {
            let mut mine = vec![false; count];
            for (triangle, &part) in faces.triangles.iter().zip(&faces.parts) {
                if part == Some(kind) {
                    for &i in triangle {
                        mine[i as usize] = true;
                    }
                }
            }
            (0..count as u32)
                .filter(|&i| mine[i as usize])
                .collect::<Vec<_>>()
        });
        let edges = PartKind::ALL.map(|kind| part_edge(surface, kind, &part_paint[kind as usize]));
        let edge_ring = PartKind::ALL.map(|kind| {
            let edge = &edges[kind as usize];
            let mut on_edge = vec![false; count];
            for &i in edge {
                on_edge[i as usize] = true;
            }
            let mut ring = Vec::new();
            for &i in edge {
                for &n in &neighbours[starts[i as usize] as usize..starts[i as usize + 1] as usize]
                {
                    if !on_edge[n as usize] {
                        on_edge[n as usize] = true;
                        ring.push(n);
                    }
                }
            }
            ring.sort_unstable();
            ring
        });
        Self {
            paint,
            starts,
            neighbours,
            spacing,
            owner,
            part_paint,
            edges,
            edge_ring,
        }
    }

    fn neighbours_of(&self, i: usize) -> &[u32] {
        &self.neighbours[self.starts[i] as usize..self.starts[i + 1] as usize]
    }

    /// How many points the field has.
    pub fn points(&self) -> usize {
        self.owner.len()
    }
}

/// The paint points along the edge of the part `kind`: those its triangles share with
/// other triangles, or, where it shares none (a part with its own copies of its seam
/// points), those on the border of its triangles.
fn part_edge(surface: &Surface, kind: PartKind, paint: &[u32]) -> Vec<u32> {
    let count = surface.points.len();
    let mut theirs = vec![false; count];
    let mut mine = vec![false; count];
    for (triangle, part) in surface.triangles() {
        for i in triangle {
            if part == Some(kind) {
                mine[i as usize] = true;
            } else {
                theirs[i as usize] = true;
            }
        }
    }
    let shared: Vec<u32> = paint
        .iter()
        .copied()
        .filter(|&i| theirs[i as usize] && mine[i as usize])
        .collect();
    if !shared.is_empty() {
        return shared;
    }
    // Edges used by one triangle of the part only.
    let mut edges: Vec<(u32, u32)> = surface
        .triangles()
        .filter(|&(_, part)| part == Some(kind))
        .flat_map(|([a, b, c], _)| [(a, b), (b, c), (c, a)])
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    edges.sort_unstable();
    let mut border = vec![false; count];
    let mut at = 0;
    while at < edges.len() {
        let mut end = at + 1;
        while end < edges.len() && edges[end] == edges[at] {
            end += 1;
        }
        if end - at == 1 {
            border[edges[at].0 as usize] = true;
            border[edges[at].1 as usize] = true;
        }
        at = end;
    }
    paint
        .iter()
        .copied()
        .filter(|&i| border[i as usize])
        .collect()
}

/// A box the paint rubs against in one step, and the motion of the paint, all in the
/// frame of the points that are given with it (the car's, or a part's).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rub {
    pub shape: ObstacleShape,
    /// Unit vector from the paint into the box.
    pub normal: Vec3,
    /// Velocity of the frame's centre of mass and its spin, in the frame's axes.
    pub linear: Vec3,
    pub angular: Vec3,
    pub centre: Vec3,
}

impl Rub {
    /// The fastest closing and sliding speeds (m/s) of the points `at`, to tell whether
    /// this rub can wear anything.
    pub fn speeds(&self, at: impl Iterator<Item = Vec3>) -> (f32, f32) {
        at.fold((0.0_f32, 0.0_f32), |(press, slide), p| {
            let v = self.linear + self.angular.cross(p - self.centre);
            let into = v.dot(self.normal);
            let along = (v - self.normal * into).length();
            (press.max(into), slide.max(along))
        })
    }

    pub fn wears(&self, (press, slide): (f32, f32)) -> bool {
        press > PRESS_MIN_MPS || slide > SLIDE_MIN_MPS
    }
}

/// The paint damage of one car.
pub struct PaintDamage {
    topology: Arc<PaintTopology>,
    scuff: Vec<f32>,
    scratch: Vec<f32>,
    chip: Vec<f32>,
    /// Unit vector across the scratch lines (zero where there are none), in the car frame.
    across: Vec<Vec3>,
    /// The state of each part when last seen, to mark the edges of those that came loose
    /// or off.
    seen: [PartState; PART_COUNT],
    /// The positions `crushed` last saw, and which points it found moved since then: only
    /// the bend around those is measured again, so a later hit elsewhere does not mark an
    /// older dent by its own speed.
    last: Vec<Vec3>,
    moved: Vec<bool>,
    /// Counts the changes; 0 is undamaged.
    version: u64,
}

impl PaintDamage {
    /// Undamaged paint on `surface`; `topology` is that of an earlier build of the same
    /// surface, to reuse.
    pub fn new(surface: &Surface, topology: Option<Arc<PaintTopology>>) -> Self {
        let count = surface.points.len();
        let topology = topology
            .filter(|t| t.points() == count)
            .unwrap_or_else(|| Arc::new(PaintTopology::new(surface)));
        Self {
            topology,
            scuff: vec![0.0; count],
            scratch: vec![0.0; count],
            chip: vec![0.0; count],
            across: vec![Vec3::ZERO; count],
            seen: [PartState::Attached; PART_COUNT],
            last: surface.points.clone(),
            moved: vec![false; count],
            version: 0,
        }
    }

    pub fn topology(&self) -> Arc<PaintTopology> {
        Arc::clone(&self.topology)
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn scuff(&self) -> &[f32] {
        &self.scuff
    }

    pub fn scratch(&self) -> &[f32] {
        &self.scratch
    }

    pub fn chip(&self) -> &[f32] {
        &self.chip
    }

    pub fn across(&self) -> &[Vec3] {
        &self.across
    }

    /// The paint points of the part `kind`.
    pub fn part_points(&self, kind: PartKind) -> &[u32] {
        &self.topology.part_paint[kind as usize]
    }

    /// Bit `kind` set for each part that is loose or off: their points on the body are no
    /// longer drawn there, so the body's damage leaves them alone.
    pub fn detached(parts: &[Part]) -> u8 {
        parts
            .iter()
            .filter(|p| p.state() != PartState::Attached)
            .fold(0, |bits, p| bits | 1 << p.kind() as u8)
    }

    /// After a crushing step: marks the dented paint by the depth of the dent and the
    /// sharpness of the bend of the sheet, scaled by `speed`, the closing speed of the hit
    /// (m/s). `points` are the positions with the folds and the hood's buckle, `dented` those
    /// of the dents alone and `rest` the undamaged ones (all without the bend of the
    /// lattice, which is smooth).
    pub fn crushed(
        &mut self,
        (points, dented, rest): (&[Vec3], &[Vec3], &[Vec3]),
        speed: f32,
        detached: u8,
    ) {
        let strength = smoothstep(HIT_SPEED_LOW, HIT_SPEED_FULL, speed);
        if strength <= 0.0 {
            return;
        }
        let topology = &*self.topology;
        for &i in &topology.paint {
            let i = i as usize;
            self.moved[i] = points[i] != self.last[i];
            self.last[i] = points[i];
        }
        let mut changed = false;
        for &i in &topology.paint {
            let i = i as usize;
            let near = topology.neighbours_of(i);
            let around = self.moved[i] || near.iter().any(|&n| self.moved[n as usize]);
            if !around || is_detached(topology.owner[i], detached) {
                continue;
            }
            let moved = points[i] - rest[i];
            let mean = near
                .iter()
                .map(|&n| points[n as usize] - rest[n as usize])
                .sum::<Vec3>()
                / near.len().max(1) as f32;
            let bend = 2.0 * (moved - mean).length() / topology.spacing[i];
            let depth = dented[i].distance(rest[i]);
            let chip = strength * FOLD_CHIP * smoothstep(FOLD_LOW, FOLD_HIGH, bend);
            let scuff = strength
                * (DEEP_SCUFF * smoothstep(DEEP_LOW, DEEP_HIGH, depth)
                    + FOLD_SCUFF * smoothstep(0.5 * FOLD_LOW, FOLD_LOW, bend));
            if chip > self.chip[i] {
                self.chip[i] = chip.min(MAX_WEAR);
                changed = true;
            }
            if scuff > self.scuff[i] {
                self.scuff[i] = scuff.min(MAX_WEAR);
                changed = true;
            }
        }
        self.version += u64::from(changed);
    }

    /// The body's paint rubbing against a box for one step; `points` as in `crushed`.
    pub(crate) fn rub_body(&mut self, rub: &Rub, points: &[Vec3], detached: u8) {
        let topology = Arc::clone(&self.topology);
        let attached = topology
            .paint
            .iter()
            .copied()
            .filter(|&i| !is_detached(topology.owner[i as usize], detached));
        self.rub(rub, attached, points);
    }

    /// A part that came off rubbing against a box; `points` are its drawn points in its
    /// own frame.
    pub(crate) fn rub_part(&mut self, kind: PartKind, rub: &Rub, points: &[Vec3]) {
        let topology = Arc::clone(&self.topology);
        self.rub(
            rub,
            topology.part_paint[kind as usize].iter().copied(),
            points,
        );
    }

    fn rub(&mut self, rub: &Rub, indices: impl Iterator<Item = u32>, points: &[Vec3]) {
        let mut changed = false;
        for i in indices {
            let i = i as usize;
            let Some(&p) = points.get(i) else {
                continue;
            };
            let apart = rub.shape.distance(p);
            if apart >= TOUCH_M {
                continue;
            }
            let near = 1.0 - apart / TOUCH_M;
            let weight = near * near;
            let v = rub.linear + rub.angular.cross(p - rub.centre);
            let into = v.dot(rub.normal);
            let along = v - rub.normal * into;
            let slide_speed = along.length();
            let press = (into - PRESS_MIN_MPS).max(0.0) * DT;
            let slide = if slide_speed > SLIDE_MIN_MPS {
                slide_speed * DT
            } else {
                0.0
            };
            if press <= 0.0 && slide <= 0.0 {
                continue;
            }
            let scratch_before = self.scratch[i];
            let scuff = weight * (PRESS_SCUFF_PER_M * press + SLIDE_SCUFF_PER_M * slide);
            let scratch = weight * SLIDE_SCRATCH_PER_M * slide;
            let chip = weight
                * (PRESS_CHIP * (into - CHIP_MIN_MPS).max(0.0).powi(2) * DT
                    + WEAR_THROUGH_PER_M * slide * (scratch_before - 1.0).max(0.0));
            self.scuff[i] = (self.scuff[i] + scuff).min(MAX_WEAR);
            self.scratch[i] = (scratch_before + scratch).min(MAX_WEAR);
            self.chip[i] = (self.chip[i] + chip).min(MAX_WEAR);
            if scratch > 0.0 {
                let mut new = along.cross(rub.normal).normalize_or_zero();
                if new.dot(AXIS_SIDE) < 0.0 {
                    new = -new;
                }
                let old = self.across[i];
                if old.dot(new) < 0.0 {
                    new = -new;
                }
                self.across[i] = (old * scratch_before + new * scratch).normalize_or(new);
            }
            changed = true;
        }
        self.version += u64::from(changed);
    }

    /// Marks the edges of the parts that have come loose or off since the last call.
    pub fn parts_changed(&mut self, parts: &[Part]) {
        let topology = Arc::clone(&self.topology);
        let mut changed = false;
        for (part, seen) in parts.iter().zip(&mut self.seen) {
            let state = part.state();
            if state == *seen {
                continue;
            }
            *seen = state;
            let (chip, scuff) = match state {
                PartState::Attached => continue,
                PartState::Loose => (EDGE_CHIP_LOOSE, EDGE_SCUFF_LOOSE),
                PartState::Off => (EDGE_CHIP_OFF, EDGE_SCUFF_OFF),
            };
            let kind = part.kind() as usize;
            let marks = [
                (&topology.edges[kind], 1.0),
                (&topology.edge_ring[kind], EDGE_RING),
            ];
            for (points, share) in marks {
                for &i in points {
                    let i = i as usize;
                    self.chip[i] = self.chip[i].max(chip * share);
                    self.scuff[i] = self.scuff[i].max(scuff * share);
                }
            }
            changed = true;
        }
        self.version += u64::from(changed);
    }

    /// Appends two words per point for the GPU (`car.wgsl`, `PaintWear`): scuff in bits 0
    /// to 9, scratch in 10 to 20 and chip in 21 to 31 (each a share of `MAX_WEAR`), then the
    /// direction across the scratches, octahedral, as two 16-bit signed normalized values
    /// (x low).
    pub fn pack(&self, out: &mut Vec<u32>) {
        let quantize = |value: f32, bits: u32| {
            let top = ((1_u32 << bits) - 1) as f32;
            ((value / MAX_WEAR).clamp(0.0, 1.0) * top).round() as u32
        };
        for (((&scuff, &scratch), &chip), &across) in self
            .scuff
            .iter()
            .zip(&self.scratch)
            .zip(&self.chip)
            .zip(&self.across)
        {
            out.push(quantize(scuff, 10) | quantize(scratch, 11) << 10 | quantize(chip, 11) << 21);
            let [x, y] = octahedral(across);
            out.push(snorm16(x) | snorm16(y) << 16);
        }
    }
}

/// Whether a point of `owner` belongs to a part flagged in `detached`.
fn is_detached(owner: Option<PartKind>, detached: u8) -> bool {
    owner.is_some_and(|kind| detached & (1 << kind as u8) != 0)
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The octahedral encoding of a direction: two values in [-1, 1]. Zero stays zero.
fn octahedral(v: Vec3) -> [f32; 2] {
    let sum = v.x.abs() + v.y.abs() + v.z.abs();
    if sum <= 0.0 {
        return [0.0, 0.0];
    }
    let n = v / sum;
    if n.z >= 0.0 {
        return [n.x, n.y];
    }
    let sign = |a: f32| if a >= 0.0 { 1.0 } else { -1.0 };
    [(1.0 - n.y.abs()) * sign(n.x), (1.0 - n.x.abs()) * sign(n.y)]
}

/// A value in [-1, 1] as a 16-bit signed normalized number (as WGSL's `unpack2x16snorm`
/// reads it).
fn snorm16(value: f32) -> u32 {
    u32::from((value.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WGSL's `unpack2x16snorm` and the decoding in `car.wgsl`.
    fn decode(word: u32) -> Vec3 {
        let value = |bits: u32| ((bits as u16 as i16) as f32 / 32767.0).max(-1.0);
        let (x, y) = (value(word & 0xffff), value(word >> 16));
        let mut v = Vec3::new(x, y, 1.0 - x.abs() - y.abs());
        let t = (-v.z).max(0.0);
        v.x += if v.x >= 0.0 { -t } else { t };
        v.y += if v.y >= 0.0 { -t } else { t };
        v.normalize()
    }

    #[test]
    fn directions_survive_packing() {
        for v in [
            Vec3::X,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
            Vec3::new(0.3, -0.4, -0.866).normalize(),
            Vec3::new(-0.7, 0.1, 0.2).normalize(),
            Vec3::new(0.0, 0.6, -0.8),
        ] {
            let [x, y] = octahedral(v);
            let back = decode(snorm16(x) | snorm16(y) << 16);
            assert!(back.distance(v) < 1e-3, "{v} -> {back}");
        }
    }

    #[test]
    fn amounts_survive_packing() {
        let surface = crate::car_body::surface();
        let mut paint = PaintDamage::new(&surface, None);
        let i = paint.topology.paint[10] as usize;
        (paint.scuff[i], paint.scratch[i], paint.chip[i]) = (0.25, 1.5, MAX_WEAR);
        let mut words = Vec::new();
        paint.pack(&mut words);
        assert_eq!(words.len(), 2 * surface.points.len());
        let word = words[2 * i];
        let read = |shift: u32, bits: u32| {
            ((word >> shift) & ((1 << bits) - 1)) as f32 / ((1 << bits) - 1) as f32 * MAX_WEAR
        };
        assert!((read(0, 10) - 0.25).abs() < 0.002);
        assert!((read(10, 11) - 1.5).abs() < 0.001);
        assert!((read(21, 11) - MAX_WEAR).abs() < 1e-6);
        assert!(words.iter().enumerate().all(|(k, &w)| k / 2 == i || w == 0));
    }

    #[test]
    fn every_part_has_an_edge_and_paint() {
        let surface = crate::car_body::surface();
        let topology = PaintTopology::new(&surface);
        // The generated body has the first five parts.
        for kind in &PartKind::ALL[..5] {
            let k = *kind as usize;
            assert!(!topology.part_paint[k].is_empty(), "{kind:?}");
            assert!(!topology.edges[k].is_empty(), "{kind:?}");
            assert!(
                topology.edges[k].len() < topology.part_paint[k].len(),
                "{kind:?}"
            );
        }
        assert!(
            topology
                .neighbours
                .iter()
                .all(|&n| (n as usize) < surface.points.len())
        );
    }
}
