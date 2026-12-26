//! What the skinned parts of the models are drawn with (`models`): pipelines whose vertex
//! stage lets the bones carry each vertex, in the main pass and in both shadow passes, and
//! the poses of a frame in a buffer. Nothing of it exists before a level shows a skinned
//! model.
//!
//! The poses of all objects of one file lie one after another in the order of their
//! instances, so that one draw shows them all. They are in a storage buffer or, on an adapter
//! that has none in the vertex shader, in blocks of a uniform buffer; a block holds so many
//! models, and each takes a draw.

use std::ops::Range;

use glam::Mat4;

use super::mesh::{INSTANCE_LAYOUT, VERTEX_LAYOUT};
use super::models::{self, Pipelines, UV_LAYOUT};
use super::{LitPipeline, SceneRenderer};
use crate::gpu::Gpu;
use crate::rig::{ROWS_PER_JOINT, Rig, ShownPose};

/// The files of the shader in `assets/shaders/`. That of the models comes before them, one
/// of the two for the poses between.
const SHADER_FILE: &str = "skinned.wgsl";
const STORAGE_FILE: &str = "skinned_storage.wgsl";
const UNIFORM_FILE: &str = "skinned_uniform.wgsl";
/// All that a change of has to be noticed.
pub(crate) const SHADER_FILES: [&str; 3] = [SHADER_FILE, STORAGE_FILE, UNIFORM_FILE];

/// `rig::influence` of each vertex.
const INFLUENCE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 8,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![8 => Uint8x4, 9 => Unorm8x4],
};

const BYTES_PER_ROW: usize = size_of::<[f32; 4]>();
/// What a uniform block can hold on every adapter, in rows of the shader's `Poses`.
const UNIFORM_BLOCK_ROWS: usize = (64 << 10) / BYTES_PER_ROW;
/// The same without the header; the length of the array in `skinned_uniform.wgsl`.
const UNIFORM_ROWS: usize = UNIFORM_BLOCK_ROWS - 1;

/// How the vertex shader reads the poses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Binding {
    Storage,
    Uniform,
}

/// How the poses of a file are divided over its buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Blocks {
    count: usize,
    /// Models in a block, and so in a draw.
    models: usize,
    /// Rows of a block, with its header.
    rows: usize,
}

impl Blocks {
    /// Room for at least `models` models of `joints` joints, of which there are at most 128.
    fn for_models(binding: Binding, joints: usize, models: usize) -> Self {
        match binding {
            Binding::Storage => {
                let models = models.next_power_of_two();
                Self {
                    count: 1,
                    models,
                    rows: 1 + models * ROWS_PER_JOINT * joints,
                }
            }
            Binding::Uniform => {
                let fit = UNIFORM_ROWS / (ROWS_PER_JOINT * joints);
                Self {
                    count: models.div_ceil(fit).next_power_of_two(),
                    models: fit,
                    rows: UNIFORM_BLOCK_ROWS,
                }
            }
        }
    }

    fn room(&self) -> usize {
        self.count * self.models
    }

    fn bytes(&self) -> wgpu::BufferAddress {
        (self.rows * BYTES_PER_ROW) as wgpu::BufferAddress
    }

    /// Which of `models` models each block in use has.
    fn draws(self, models: usize) -> impl Iterator<Item = Range<usize>> {
        let starts = (0..models).step_by(self.models);
        starts.map(move |first| first..(first + self.models).min(models))
    }
}

/// The poses of the objects of one file.
pub(super) struct Poses {
    joints: usize,
    /// The rows of the frame being prepared, without headers.
    rows: Vec<[f32; 4]>,
    blocks: Blocks,
    buffer: wgpu::Buffer,
    /// One for each block.
    groups: Vec<wgpu::BindGroup>,
}

/// What all skinned models share.
pub(super) struct Skinning {
    binding: Binding,
    layout: wgpu::BindGroupLayout,
}

impl Skinning {
    pub(super) fn new(gpu: &Gpu) -> Self {
        let (binding, ty) = if gpu.vertex_storage() {
            let ty = wgpu::BufferBindingType::Storage { read_only: true };
            (Binding::Storage, ty)
        } else {
            (Binding::Uniform, wgpu::BufferBindingType::Uniform)
        };
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pose layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        Self { binding, layout }
    }

    /// Builds the pipelines from the shader files as they are now. The vertex buffers are a
    /// mesh, its instances, its influences and, in the main pass, its texture coordinates.
    pub(super) fn pipelines(
        &self,
        renderer: &SceneRenderer,
        materials: &wgpu::BindGroupLayout,
    ) -> Result<Pipelines, String> {
        renderer.load_joined(&shader_files(self.binding), |shader| {
            let bent = [
                Some(VERTEX_LAYOUT),
                Some(INSTANCE_LAYOUT),
                Some(INFLUENCE_LAYOUT),
            ];
            // The poses are group 3 in all passes; a shadow pass has nothing before them.
            let shadow = |label, entry_point| {
                let groups = [None, None, Some(&self.layout)];
                shader.depth_only(label, &groups, entry_point, &bent, None)
            };
            let [mesh, instances, influences] = bent.clone();
            Pipelines {
                main: shader.lit(&LitPipeline {
                    label: "skinned pipeline",
                    layout: &shader.layout("skinned pipeline layout", &[materials, &self.layout]),
                    entry_points: ("vs_skinned", "fs_model"),
                    buffers: &[mesh, instances, influences, Some(UV_LAYOUT)],
                    cull: None,
                    blended: false,
                }),
                near_shadow: shadow("skinned shadow pipeline", "vs_skinned_shadow"),
                far_shadow: shadow("skinned far shadow pipeline", "vs_skinned_shadow_far"),
            }
        })
    }

    /// Room for the poses of a file whose skin has `joints` joints.
    pub(super) fn poses(&self, gpu: &Gpu, joints: usize) -> Poses {
        let blocks = Blocks::for_models(self.binding, joints, 1);
        let (buffer, groups) = self.buffer(gpu, joints, blocks);
        Poses {
            joints,
            rows: Vec::new(),
            blocks,
            buffer,
            groups,
        }
    }

    fn buffer(
        &self,
        gpu: &Gpu,
        joints: usize,
        blocks: Blocks,
    ) -> (wgpu::Buffer, Vec<wgpu::BindGroup>) {
        let size = blocks.bytes();
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("poses"),
            size: size * blocks.count as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::COPY_DST
                | match self.binding {
                    Binding::Storage => wgpu::BufferUsages::STORAGE,
                    Binding::Uniform => wgpu::BufferUsages::UNIFORM,
                },
            mapped_at_creation: false,
        });
        let header = [joints as f32, 0.0, 0.0, 0.0];
        let block = |index: usize| {
            let offset = index as wgpu::BufferAddress * size;
            gpu.queue
                .write_buffer(&buffer, offset, bytemuck::cast_slice(&header));
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pose bind group"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset,
                        size: wgpu::BufferSize::new(size),
                    }),
                }],
            })
        };
        let groups = (0..blocks.count).map(block).collect();
        (buffer, groups)
    }
}

impl Poses {
    /// Begins a frame.
    pub(super) fn clear(&mut self) {
        self.rows.clear();
    }

    /// Adds the pose of the next instance. `placed` is room to work in.
    pub(super) fn add(&mut self, rig: &Rig, shown: Option<ShownPose>, placed: &mut Vec<Mat4>) {
        rig.pose(shown, placed, &mut self.rows);
    }

    /// Uploads the poses of the frame.
    pub(super) fn write(&mut self, gpu: &Gpu, skinning: &Skinning) {
        let rows_per_model = ROWS_PER_JOINT * self.joints;
        let models = self.rows.len() / rows_per_model;
        if models > self.blocks.room() {
            self.blocks = Blocks::for_models(skinning.binding, self.joints, models);
            (self.buffer, self.groups) = skinning.buffer(gpu, self.joints, self.blocks);
        }
        let blocks = self.rows.chunks(self.blocks.models * rows_per_model);
        for (index, rows) in blocks.enumerate() {
            let start = index as wgpu::BufferAddress * self.blocks.bytes();
            let offset = start + BYTES_PER_ROW as wgpu::BufferAddress;
            gpu.queue
                .write_buffer(&self.buffer, offset, bytemuck::cast_slice(rows));
        }
    }

    /// The draws for `models` instances: which of them each shows, and its bind group.
    pub(super) fn draws(
        &self,
        models: usize,
    ) -> impl Iterator<Item = (Range<usize>, &wgpu::BindGroup)> {
        self.blocks.draws(models).zip(&self.groups)
    }
}

/// What is joined after the scene's shader.
fn shader_files(binding: Binding) -> [&'static str; 3] {
    let poses = match binding {
        Binding::Storage => STORAGE_FILE,
        Binding::Uniform => UNIFORM_FILE,
    };
    [models::SHADER_FILE, poses, SHADER_FILE]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::render::joined_files;
    use crate::shader::ShaderSource;

    #[test]
    fn the_skinned_shader_joins_the_model_shader_with_either_kind_of_poses() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for binding in [Binding::Storage, Binding::Uniform] {
            let files = joined_files(&assets, &shader_files(binding));
            let source = ShaderSource::read(&files).expect("they are there");
            let shader = source.check().unwrap_or_else(|err| panic!("{err}"));
            for entry_point in ["vs_skinned", "vs_skinned_shadow", "vs_skinned_shadow_far"] {
                assert!(shader.has_entry_point(entry_point), "{entry_point}");
            }
            if binding == Binding::Uniform {
                let size = UNIFORM_BLOCK_ROWS * BYTES_PER_ROW;
                assert_eq!(shader.struct_size("Poses"), Some(size));
            }
        }
    }

    #[test]
    fn storage_takes_all_models_in_one_draw() {
        let blocks = Blocks::for_models(Binding::Storage, 36, 20);
        assert_eq!((blocks.count, blocks.room()), (1, 32));
        assert_eq!(blocks.bytes(), 16 + 32 * 36 * 48);
        assert_eq!(blocks.draws(20).collect::<Vec<_>>(), vec![0..20]);
        assert_eq!(blocks.draws(0).count(), 0);
    }

    #[test]
    fn uniform_blocks_share_the_models_among_draws() {
        for (joints, fit) in [(36, 37), (128, 10), (1, 1365)] {
            for models in [1, fit, fit + 1, 5 * fit] {
                let blocks = Blocks::for_models(Binding::Uniform, joints, models);
                assert_eq!((blocks.models, blocks.bytes()), (fit, 64 << 10));
                assert!(blocks.rows > blocks.models * ROWS_PER_JOINT * joints);
                let draws: Vec<_> = blocks.draws(models).collect();
                assert!(models <= blocks.room() && draws.len() <= blocks.count);
                assert_eq!(draws.iter().map(|draw| draw.len()).sum::<usize>(), models);
                assert!(draws.iter().all(|draw| draw.len() <= fit));
                assert!(draws.windows(2).all(|pair| pair[0].end == pair[1].start));
            }
        }
    }
}
