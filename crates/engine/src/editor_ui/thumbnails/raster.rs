//! A picture of a model drawn by the processor, so that no second thread needs the GPU: seen
//! from one fixed side without perspective, the base colour and its texture, lit from the
//! side of the viewer.

use glam::{Mat4, Vec3};

use crate::model::Model;
use crate::texture::{ImageRgba8, linear_to_srgb, srgb_to_linear};

/// Samples per side of a texel of the picture, to soften the edges.
const SAMPLES: usize = 2;
/// Samples that are tried for all triangles together: far above an ordinary model, and a
/// bound for one made of many triangles that each cover the picture.
const MOST_TRIED: u64 = 40_000_000;

/// A corner in the picture: `at` in samples with the depth, larger nearer.
#[derive(Clone, Copy)]
struct Corner {
    at: Vec3,
    uv: [f32; 2],
}

/// The picture of `model`, `side` x `side`, clear around the model.
pub(super) fn draw(model: &Model, side: usize) -> Result<ImageRgba8, &'static str> {
    let bounds = model.bounds.ok_or("it has no triangles")?;
    // Towards the viewer.
    let near = Vec3::new(0.62, 0.48, 0.62).normalize();
    let right = (-near).cross(Vec3::Y).normalize();
    let up = right.cross(-near);
    let light = (near + up * 0.6 + right * 0.3).normalize();
    let centre = (bounds.min + bounds.max) / 2.0;
    let view = |p: Vec3| {
        let p = p - centre;
        Vec3::new(p.dot(right), p.dot(up), p.dot(near))
    };
    // The corners of the box give how much room the model takes at most.
    let half = (bounds.max - bounds.min) / 2.0;
    let reach = |axis: Vec3| half.dot(axis.abs());
    let widest = reach(right).max(reach(up));
    if !(widest.is_finite() && widest > 0.0) {
        return Err("it has no size");
    }

    let size = side * SAMPLES;
    let scale = (size as f32 / 2.0 - SAMPLES as f32) / widest;
    let middle = size as f32 / 2.0;
    let mut depth = vec![f32::NEG_INFINITY; size * size];
    let mut colour = vec![[0.0_f32; 3]; size * size];
    let mut tried = 0_u64;

    let mut worlds: Vec<Mat4> = Vec::with_capacity(model.nodes.len());
    for node in &model.nodes {
        let parent = node.parent.and_then(|parent| worlds.get(parent));
        let world = parent.map_or(node.transform, |parent| *parent * node.transform);
        worlds.push(world);
        if node.only_collides() {
            continue;
        }
        let Some(mesh) = node.mesh.and_then(|mesh| model.meshes.get(mesh)) else {
            continue;
        };
        for primitive in &mesh.primitives {
            let material = primitive.material.and_then(|m| model.materials.get(m));
            let base = material.map_or([1.0; 4], |m| m.base_color);
            let texture = material
                .and_then(|m| m.base_color_texture)
                .and_then(|image| model.images.get(image));
            for triangle in primitive.indices.chunks(3) {
                let &[a, b, c] = triangle else {
                    continue;
                };
                let corner = |index: u32| {
                    let index = index as usize;
                    let position = *primitive.positions.get(index)?;
                    Some(world.transform_point3(Vec3::from(position)))
                };
                let (Some(pa), Some(pb), Some(pc)) = (corner(a), corner(b), corner(c)) else {
                    continue;
                };
                let normal = (pb - pa).cross(pc - pa).normalize_or_zero();
                // Both sides are lit alike: some models are wound either way.
                let lit = 0.3 + 0.7 * normal.dot(light).abs();
                let on_picture = |p: Vec3, index: u32| {
                    let p = view(p);
                    Corner {
                        at: Vec3::new(middle + p.x * scale, middle - p.y * scale, p.z),
                        uv: primitive
                            .uvs
                            .get(index as usize)
                            .copied()
                            .unwrap_or_default(),
                    }
                };
                let corners = [on_picture(pa, a), on_picture(pb, b), on_picture(pc, c)];
                fill(&corners, size, &mut tried, |place, z, uv| {
                    if z <= depth[place] {
                        return;
                    }
                    depth[place] = z;
                    let texel = texture.map_or([1.0; 3], |image| sample(image, uv));
                    colour[place] = std::array::from_fn(|i| base[i] * texel[i] * lit);
                });
                if tried > MOST_TRIED {
                    return Err("it is too much to draw");
                }
            }
        }
    }

    let mut pixels = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0.0_f32; 3];
            let mut covered = 0_u8;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let place = (y * SAMPLES + sy) * size + x * SAMPLES + sx;
                    if depth[place] > f32::NEG_INFINITY {
                        covered += 1;
                        for (sum, value) in sum.iter_mut().zip(colour[place]) {
                            *sum += value;
                        }
                    }
                }
            }
            let count = f32::from(covered.max(1));
            pixels.extend(sum.map(|value| linear_to_srgb(value / count)));
            pixels.push((usize::from(covered) * 255 / (SAMPLES * SAMPLES)) as u8);
        }
    }
    Ok(ImageRgba8 {
        width: side as u32,
        height: side as u32,
        pixels,
    })
}

/// Calls `put` for each sample inside the triangle, with its place, depth and texture
/// coordinates.
fn fill(
    corners: &[Corner; 3],
    size: usize,
    tried: &mut u64,
    mut put: impl FnMut(usize, f32, [f32; 2]),
) {
    let [a, b, c] = corners;
    let area = |p: Vec3, q: Vec3, x: f32, y: f32| (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x);
    let whole = area(a.at, b.at, c.at.x, c.at.y);
    if !whole.is_finite() || whole.abs() < 1e-6 {
        return;
    }
    let low = a.at.min(b.at).min(c.at);
    let high = a.at.max(b.at).max(c.at);
    let range = |low: f32, high: f32| {
        let from = low.floor().max(0.0) as usize;
        from..(high.ceil().max(0.0) as usize).min(size)
    };
    let (columns, rows) = (range(low.x, high.x), range(low.y, high.y));
    *tried += 1 + (columns.len() * rows.len()) as u64;
    for row in rows {
        for column in columns.clone() {
            let (x, y) = (column as f32 + 0.5, row as f32 + 0.5);
            let wa = area(b.at, c.at, x, y) / whole;
            let wb = area(c.at, a.at, x, y) / whole;
            let wc = 1.0 - wa - wb;
            if wa < 0.0 || wb < 0.0 || wc < 0.0 {
                continue;
            }
            let z = wa * a.at.z + wb * b.at.z + wc * c.at.z;
            let uv = std::array::from_fn(|i| wa * a.uv[i] + wb * b.uv[i] + wc * c.uv[i]);
            put(row * size + column, z, uv);
        }
    }
}

/// The linear colour of the texel at `uv`, which repeats.
fn sample(image: &ImageRgba8, uv: [f32; 2]) -> [f32; 3] {
    let at = |value: f32, side: u32| {
        let part = value - value.floor();
        // A value that is not a number gives the first texel.
        ((part * side as f32) as u32).min(side.saturating_sub(1)) as usize
    };
    let place = (at(uv[1], image.height) * image.width as usize + at(uv[0], image.width)) * 4;
    image
        .pixels
        .get(place..place + 3)
        .map_or([1.0; 3], |texel| {
            std::array::from_fn(|i| srgb_to_linear(texel[i]))
        })
}
