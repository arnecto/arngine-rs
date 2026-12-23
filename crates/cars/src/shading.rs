//! Smooth shading of triangle surfaces with welded points (spec section 3.12): the normal
//! of a corner is the mean, weighted by their angles there, of the normals of the faces
//! around its point that
//! differ from its own face by less than the crease angle, so that curved panels and dents
//! look smooth while panel edges and folds stay sharp. Faces of different groups (the
//! body and each detachable part) do not smooth into each other, so a part that comes off
//! takes its shading along. The normals are kept and recomputed only around faces whose
//! corners moved, and all buffers are allocated once. No GPU dependency.

use std::collections::HashMap;

use glam::{Mat3A, Vec3, Vec3A};

use crate::car_body::{CABIN_COLOUR_COUNT, LOOK_COUNT, PART_COUNT, PartKind, Split, Surface};

/// Faces meeting at a larger angle keep a sharp edge: cos(35 degrees).
const CREASE_COS: f32 = 0.819_152;

/// A cut point whose faces all lie within this angle of each other is shaded as part of
/// the edge it was cut from: cos(20 degrees).
const FLAT_COS: f32 = 0.939_693;

/// The group of a face that belongs to `part`.
pub fn group_of(part: Option<PartKind>) -> u8 {
    part.map_or(0, |kind| 1 + kind as u8)
}

/// The group of the dark faces under the parts, which do not smooth into the outside.
const INNER_GROUP: u8 = 1 + PART_COUNT as u8;

/// Where the lists of a surface's triangles begin among the faces of its `Shading`.
pub struct FaceStarts {
    pub looks: [usize; LOOK_COUNT],
    pub inner: usize,
    pub lining: [usize; CABIN_COLOUR_COUNT],
}

/// Which faces meet at which point, and their current normals.
pub struct Shading {
    faces: Vec<[u32; 3]>,
    groups: Vec<u8>,
    /// The faces around point `i` are `around[start[i]..start[i + 1]]`.
    start: Vec<u32>,
    around: Vec<u32>,
    /// By face: the angle at each corner. It weighs the face's normal there, so that
    /// splitting a flat triangle (the crease cuts) leaves the normals as they were.
    angles: Vec<[f32; 3]>,
    units: Vec<Vec3>,
    /// By face: where its corners were when its normal was computed.
    seen: Vec<[Vec3; 3]>,
    /// By face: the shading normals of its corners.
    corners: Vec<[Vec3; 3]>,
    /// By point: whether a face around it moved; only used during `update`.
    stale: Vec<bool>,
    /// The points cut into edges, and for each point its place in that list.
    splits: Vec<Split>,
    split_of: Vec<Option<u32>>,
}

impl Shading {
    /// For faces over `point_count` points, each with its group. The normals are zero until
    /// `update`.
    pub fn new(point_count: usize, faces: impl IntoIterator<Item = ([u32; 3], u8)>) -> Self {
        let (faces, groups): (Vec<_>, Vec<_>) = faces.into_iter().unzip();
        let mut start = vec![0_u32; point_count + 1];
        for &point in faces.iter().flatten() {
            start[point as usize + 1] += 1;
        }
        for i in 0..point_count {
            start[i + 1] += start[i];
        }
        let mut next = start.clone();
        let mut around = vec![0; 3 * faces.len()];
        for (face, triangle) in faces.iter().enumerate() {
            for &point in triangle {
                let slot = &mut next[point as usize];
                around[*slot as usize] = face as u32;
                *slot += 1;
            }
        }
        let angles = vec![[0.0; 3]; faces.len()];
        let units = vec![Vec3::ZERO; faces.len()];
        // Unequal to any position, so that the first update computes everything.
        let seen = vec![[Vec3::NAN; 3]; faces.len()];
        let corners = vec![[Vec3::ZERO; 3]; faces.len()];
        let stale = vec![false; point_count];
        Self {
            faces,
            groups,
            start,
            around,
            angles,
            units,
            seen,
            corners,
            stale,
            splits: Vec::new(),
            split_of: vec![None; point_count],
        }
    }

    /// The faces of a car body: the looks, the dark faces under the parts, the lining.
    pub fn of_surface(surface: &Surface) -> (Self, FaceStarts) {
        let mut next = 0;
        let mut after = |length| {
            let start = next;
            next += length;
            start
        };
        // Fields are filled in the order written here, which is the order of the faces.
        let starts = FaceStarts {
            looks: surface.looks.each_ref().map(|f| after(f.triangles.len())),
            inner: after(surface.inner.len()),
            lining: surface.lining.each_ref().map(|f| after(f.triangles.len())),
        };
        let looks = surface
            .triangles()
            .map(|(triangle, part)| (triangle, group_of(part)));
        let inner = surface.inner.iter().map(|&t| (t, INNER_GROUP));
        let lining = surface.lining.iter().flat_map(|faces| {
            faces
                .triangles
                .iter()
                .zip(&faces.parts)
                .map(|(&triangle, &part)| (triangle, group_of(part)))
        });
        let mut shading = Self::new(surface.points.len(), looks.chain(inner).chain(lining));
        shading.set_splits(&surface.splits);
        (shading, starts)
    }

    /// Says which points were cut into edges; each comes after the ends of its edge.
    fn set_splits(&mut self, splits: &[Split]) {
        self.splits = splits.to_vec();
        for (i, split) in (0..).zip(splits) {
            self.split_of[split.point as usize] = Some(i);
        }
    }

    /// Brings the normals of the faces of the groups passing `wanted` up to date with
    /// `points`.
    pub fn update(&mut self, points: &[Vec3], wanted: impl Fn(u8) -> bool) {
        for (face, triangle) in self.faces.iter().enumerate() {
            if !wanted(self.groups[face]) {
                continue;
            }
            let now = triangle.map(|i| points[i as usize]);
            if now == self.seen[face] {
                continue;
            }
            self.seen[face] = now;
            let [a, b, c] = now;
            self.units[face] = (b - a).cross(c - a).normalize_or_zero();
            self.angles[face] = corner_angles(now);
            for &point in triangle {
                self.stale[point as usize] = true;
            }
        }
        // A cut point is shaded from the ends of its edge.
        for split in &self.splits {
            if split.ends.iter().any(|&end| self.stale[end as usize]) {
                self.stale[split.point as usize] = true;
            }
        }
        for (face, triangle) in self.faces.iter().enumerate() {
            if wanted(self.groups[face]) && triangle.iter().any(|&i| self.stale[i as usize]) {
                self.corners[face] = self.smoothed(face);
            }
        }
        self.stale.fill(false);
    }

    /// The shading normals of the three corners of `face`, as of the last `update`.
    pub fn normals(&self, face: usize) -> [Vec3; 3] {
        self.corners[face]
    }

    fn smoothed(&self, face: usize) -> [Vec3; 3] {
        let own = self.units[face];
        let group = self.groups[face];
        self.faces[face].map(|point| self.normal_at(point, own, group))
    }

    /// The normal at `point` of a face of `group` whose own normal is `own`.
    fn normal_at(&self, point: u32, own: Vec3, group: u8) -> Vec3 {
        let range = self.start[point as usize] as usize..self.start[point as usize + 1] as usize;
        let around = self.around[range]
            .iter()
            .map(|&face| face as usize)
            .filter(|&face| self.groups[face] == group);
        if let Some(split) = self.split_of[point as usize]
            && around
                .clone()
                .all(|face| self.units[face].dot(own) > FLAT_COS)
        {
            let split = self.splits[split as usize];
            let [a, b] = split.ends.map(|end| self.normal_at(end, own, group));
            return a.lerp(b, split.share).try_normalize().unwrap_or(own);
        }
        let mut sum = Vec3::ZERO;
        for face in around {
            if self.units[face].dot(own) > CREASE_COS {
                let corner = self.faces[face].iter().position(|&p| p == point);
                sum += self.units[face] * corner.map_or(0.0, |i| self.angles[face][i]);
            }
        }
        sum.try_normalize().unwrap_or(own)
    }

    /// The `normals` of `face`, each turned by the matrix of its point in `turns` and
    /// brought to length 1; as they are if `turns` is empty.
    pub fn turned_normals(&self, face: usize, turns: &[Mat3A]) -> [Vec3; 3] {
        let mut normals = self.normals(face);
        if !turns.is_empty() {
            for (normal, &point) in normals.iter_mut().zip(&self.faces[face]) {
                let turned = turns[point as usize] * Vec3A::from(*normal);
                *normal = turned.normalize_or_zero().into();
            }
        }
        normals
    }

    /// Appends position and normal of the corners of `face` to `out`. `points` may have
    /// moved since the last `update`, by a deformation whose `turns` are given.
    pub fn push(&self, face: usize, points: &[Vec3], turns: &[Mat3A], out: &mut Vec<f32>) {
        let normals = self.turned_normals(face, turns);
        for (&point, normal) in self.faces[face].iter().zip(normals) {
            out.extend_from_slice(&points[point as usize].to_array());
            out.extend_from_slice(&normal.to_array());
        }
    }
}

/// The angle of a triangle at each of its corners; 0 where a side has no length.
fn corner_angles(corners: [Vec3; 3]) -> [f32; 3] {
    std::array::from_fn(|i| {
        let [at, next, last] = [0, 1, 2].map(|step| corners[(i + step) % 3]);
        let (u, v) = (next - at, last - at);
        if u == Vec3::ZERO || v == Vec3::ZERO {
            0.0
        } else {
            u.angle_between(v)
        }
    })
}

/// The points of rigid triangles, corners closer than 0.1 mm made one, and the triangles
/// as indices into them.
pub fn weld(triangles: &[[Vec3; 3]]) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut lookup: HashMap<[i32; 3], u32> = HashMap::new();
    let mut points = Vec::new();
    let faces = triangles
        .iter()
        .map(|triangle| {
            triangle.map(|p| {
                let key = (p * 1.0e4).round().as_ivec3().to_array();
                *lookup.entry(key).or_insert_with(|| {
                    points.push(p);
                    points.len() as u32 - 1
                })
            })
        })
        .collect();
    (points, faces)
}

/// Appends rigid triangles with smooth normals, welded as by `weld`. Allocates, so for
/// meshes that are built once.
pub fn smooth_vertices(triangles: &[[Vec3; 3]], out: &mut Vec<f32>) {
    let (points, faces) = weld(triangles);
    let mut shading = Shading::new(points.len(), faces.into_iter().map(|face| (face, 0)));
    shading.update(&points, |_| true);
    for face in 0..triangles.len() {
        shading.push(face, &points, &[], out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangles that share the edge along y, the second bent by `degrees`.
    fn bent(degrees: f32) -> ([Vec3; 4], [[u32; 3]; 2]) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let points = [Vec3::ZERO, Vec3::Y, Vec3::NEG_X, Vec3::new(cos, 0.0, -sin)];
        (points, [[2, 0, 1], [0, 3, 1]])
    }

    fn shading_of(degrees: f32, groups: [u8; 2]) -> Shading {
        let (points, faces) = bent(degrees);
        let mut shading = Shading::new(points.len(), faces.into_iter().zip(groups));
        shading.update(&points, |_| true);
        shading
    }

    #[test]
    fn a_gentle_bend_is_smooth_and_a_sharp_one_creased() {
        let gentle = shading_of(20.0, [0, 0]);
        // The shared corners agree, halfway between the two faces.
        let (a, b) = (gentle.normals(0)[1], gentle.normals(1)[0]);
        assert!(a.distance(b) < 1e-6, "{a} {b}");
        assert!((a.angle_between(Vec3::Z).to_degrees() - 10.0).abs() < 0.1);
        // An unshared corner keeps its face's normal.
        assert!(gentle.normals(0)[0].distance(Vec3::Z) < 1e-6);
        let sharp = shading_of(60.0, [0, 0]);
        assert!(sharp.normals(0)[1].distance(Vec3::Z) < 1e-6);
        assert!(sharp.normals(1)[0].angle_between(Vec3::Z).to_degrees() > 59.0);
    }

    #[test]
    fn groups_do_not_smooth_into_each_other_and_update_alone() {
        let mut shading = shading_of(20.0, [0, 1]);
        assert!(shading.normals(0)[1].distance(Vec3::Z) < 1e-6);
        // Turning the points only for group 1 leaves group 0 as it was.
        let (points, _) = bent(20.0);
        let turned = points.map(|p| Vec3::new(p.x, p.z, -p.y));
        shading.update(&turned, |group| group == 1);
        assert!(shading.normals(0)[1].distance(Vec3::Z) < 1e-6);
        assert!(shading.normals(1)[0].y > 0.9);
    }

    #[test]
    fn an_update_after_a_move_matches_computing_from_scratch() {
        let mut shading = shading_of(20.0, [0, 0]);
        let (mut points, faces) = bent(20.0);
        points[3].z = -0.1;
        shading.update(&points, |_| true);
        let mut fresh = Shading::new(points.len(), faces.map(|f| (f, 0)));
        fresh.update(&points, |_| true);
        for face in 0..2 {
            assert_eq!(shading.normals(face), fresh.normals(face));
        }
    }

    #[test]
    fn splitting_a_flat_triangle_keeps_the_normals_at_its_corners() {
        let (points, faces) = bent(20.0);
        // The second face split at the middle of its outer side.
        let middle = 0.5 * (points[0] + points[3]);
        let split = [points[0], points[1], points[2], points[3], middle];
        let mut shading = Shading::new(5, [faces[0], [0, 4, 1], [4, 3, 1]].map(|f| (f, 0)));
        shading.update(&split, |_| true);
        let whole = shading_of(20.0, [0, 0]);
        for (a, b) in shading.normals(0).iter().zip(whole.normals(0)) {
            assert!(a.distance(b) < 1e-3, "{a} {b}");
        }
    }

    #[test]
    fn a_cut_point_on_a_flat_edge_is_shaded_like_the_uncut_edge() {
        // Two faces bent by 15 degrees, and the second cut a quarter along their edge.
        let (points, faces) = bent(15.0);
        let cut = points[0].lerp(points[1], 0.25);
        let split = [points[0], points[1], points[2], points[3], cut];
        let mut shading = Shading::new(
            5,
            [[2, 0, 4], [2, 4, 1], [0, 3, 4], [4, 3, 1]].map(|f| (f, 0)),
        );
        shading.set_splits(&[Split {
            point: 4,
            ends: [0, 1],
            share: 0.25,
        }]);
        shading.update(&split, |_| true);
        let whole = {
            let mut shading = Shading::new(4, faces.map(|f| (f, 0)));
            shading.update(&points, |_| true);
            shading
        };
        let [_, start, end] = whole.normals(0);
        let expected = start.lerp(end, 0.25).normalize();
        assert!(shading.normals(0)[2].distance(expected) < 1e-4);
    }

    #[test]
    fn degenerate_faces_give_finite_normals() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::X * 2.0];
        let mut shading = Shading::new(3, [([0, 1, 2], 0)]);
        shading.update(&points, |_| true);
        assert!(shading.normals(0).iter().all(|n| *n == Vec3::ZERO));
    }

    #[test]
    fn rigid_triangles_are_welded_before_smoothing() {
        let (points, faces) = bent(20.0);
        let triangles = faces.map(|f| f.map(|i| points[i as usize]));
        let mut out = Vec::new();
        smooth_vertices(&triangles, &mut out);
        assert_eq!(out.len(), 36);
        // Corner 1 of the first face and corner 0 of the second are the same point.
        assert_eq!(&out[6..12], &out[18..24]);
    }
}
