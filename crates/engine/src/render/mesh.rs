//! Meshes and instances as the scene shader (`scene.wgsl`) takes them, for the engine and
//! for modules.

use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};

use crate::base::Pose;
use crate::gpu::Gpu;
use crate::stats::DrawCount;

/// Floats per vertex: position (3) + normal (3).
pub const FLOATS_PER_VERTEX: usize = 6;
/// Floats per instance: model matrix (16) + colour (3) + a number for the fragment shader:
/// in the engine's own one the checker cell size, 0 for none (1).
pub const FLOATS_PER_INSTANCE: usize = 20;

/// The layout of a mesh's vertices, `VertexInput` of the shader: vertex buffer 0.
pub const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: (FLOATS_PER_VERTEX * size_of::<f32>()) as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
};

/// The layout of the instances, `InstanceInput` of the shader: vertex buffer 1.
pub const INSTANCE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: (FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![
        2 => Float32x4,
        3 => Float32x4,
        4 => Float32x4,
        5 => Float32x4,
        6 => Float32x4
    ],
};

/// The editor's selection is mixed this far towards the highlight colour.
const HIGHLIGHT_COLOUR: [f32; 3] = [1.0, 0.9, 0.15];
const HIGHLIGHT_SHARE: f32 = 0.45;

/// `colour` as the selected object shows it.
pub fn highlighted(colour: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| colour[i] + (HIGHLIGHT_COLOUR[i] - colour[i]) * HIGHLIGHT_SHARE)
}

/// GPU buffers of one mesh. The vertex buffer is in metres in the mesh's own frame and is
/// writable, so that a mesh can change its shape.
#[derive(Clone)]
pub struct Mesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
    /// Floats per vertex.
    pub stride: usize,
    /// Time spent in `write` since whoever measures it last took it.
    pub write_time: Duration,
}

impl Mesh {
    /// A mesh of vertices of `FLOATS_PER_VERTEX` floats and the indices of its triangles.
    pub fn new(gpu: &Gpu, (vertices, indices): (Vec<f32>, Vec<u32>)) -> Self {
        let buffer = |label, data: &[u8], usage| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len() as wgpu::BufferAddress,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, data);
            buffer
        };
        Self {
            vertex_buffer: buffer(
                "mesh vertices",
                bytemuck::cast_slice(&vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            index_buffer: buffer(
                "mesh indices",
                bytemuck::cast_slice(&indices),
                wgpu::BufferUsages::INDEX,
            ),
            index_count: indices.len() as u32,
            stride: FLOATS_PER_VERTEX,
            write_time: Duration::ZERO,
        }
    }

    /// Replaces the mesh's triangles by unshared ones; no more than it was created with.
    pub fn write(&mut self, gpu: &Gpu, vertices: &[f32]) {
        self.index_count = (vertices.len() / self.stride) as u32;
        if !vertices.is_empty() {
            let start = Instant::now();
            gpu.queue
                .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(vertices));
            self.write_time += start.elapsed();
        }
    }

    /// Draws the instances `instances` of the bound instance buffer.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        counted: &mut DrawCount,
        instances: std::ops::Range<u32>,
    ) {
        self.draw_indices(pass, counted, 0..self.index_count, instances);
    }

    /// `draw` of a run of the indices only.
    pub(crate) fn draw_indices(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        counted: &mut DrawCount,
        indices: std::ops::Range<u32>,
        instances: std::ops::Range<u32>,
    ) {
        let triangles = (indices.end - indices.start) / 3;
        counted.draw(triangles, instances.end - instances.start);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(indices, 0, instances);
    }
}

/// A vertex buffer for `count` instances.
pub fn instance_buffer(gpu: &Gpu, label: &str, count: usize) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (count * FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// One instance: where it is, its colour and the number for the fragment shader.
pub fn instance(pose: Pose, colour: [f32; 3], number: f32) -> [f32; FLOATS_PER_INSTANCE] {
    let model = Mat4::from_rotation_translation(pose.rotation, pose.position);
    let mut data = [0.0; FLOATS_PER_INSTANCE];
    data[0..16].copy_from_slice(&model.to_cols_array());
    data[16..19].copy_from_slice(&colour);
    data[19] = number;
    data
}

/// Vertex data (position, normal) and indices of a box centred at its local origin,
/// with four vertices per face and counter-clockwise front faces.
pub fn box_mesh(half: Vec3) -> (Vec<f32>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(24 * FLOATS_PER_VERTEX);
    let mut indices = Vec::with_capacity(36);
    let mut first = 0;
    for axis in 0..3 {
        for sign in [-1.0_f32, 1.0] {
            let mut normal = Vec3::ZERO;
            normal[axis] = sign;
            // Two tangents with u x v = normal.
            let mut u = Vec3::ZERO;
            u[(axis + 1) % 3] = sign;
            let v = normal.cross(u);
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let position = (normal + u * a + v * b) * half;
                vertices.extend_from_slice(&position.to_array());
                vertices.extend_from_slice(&normal.to_array());
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            first += 4;
        }
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_triangles_face_outwards() {
        let half = Vec3::new(2.0, 1.0, 0.5);
        let (vertices, indices) = box_mesh(half);
        assert_eq!(
            (vertices.len(), indices.len()),
            (24 * FLOATS_PER_VERTEX, 36)
        );
        let read = |index: u32, offset: usize| {
            Vec3::from_slice(&vertices[index as usize * FLOATS_PER_VERTEX + offset..])
        };
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| read(triangle[i], 0));
            let normal = read(triangle[0], 3);
            assert!((b - a).cross(c - a).dot(normal) > 0.0);
            assert_eq!(a.abs(), half);
        }
    }
}
