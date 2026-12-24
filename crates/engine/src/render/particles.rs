//! The particles of the effects: a `RenderLayer` of the engine's own. Three meshes, one
//! instanced draw call for each shape, from one instance buffer that has room for every
//! particle there can be. With no particle nothing is set or drawn.

use glam::{Mat4, Vec3};

use super::mesh::{FLOATS_PER_INSTANCE, FLOATS_PER_VERTEX, Mesh, box_mesh, instance_buffer};
use super::{LitPipeline, MESH_BUFFERS, RenderLayer, SceneRenderer, Stage};
use crate::effects::{MAX_PARTICLES, Particle, ParticleShape};
use crate::gpu::Gpu;
use crate::stats::DrawCount;

/// The file of the particles' shader in `assets/shaders/`, joined after the scene's.
pub(crate) const SHADER_FILE: &str = "particle.wgsl";

/// The order of the instances: the solid shapes, then the blended one.
const SHAPES: [ParticleShape; 3] = [
    ParticleShape::Spark,
    ParticleShape::Shard,
    ParticleShape::Dust,
];
/// The alpha that marks a glowing particle for `fs_particle`.
const GLOW: f32 = 2.0;

struct Pipelines {
    solid: wgpu::RenderPipeline,
    dust: wgpu::RenderPipeline,
}

pub(crate) struct ParticleLayer {
    /// The meshes of `SHAPES`, in that order.
    meshes: [Mesh; 3],
    instances: wgpu::Buffer,
    /// Scratch space for the instances.
    data: Vec<f32>,
    /// How many instances of each of `SHAPES` there are.
    counts: [u32; 3],
    /// Built by `load_shader`, put to use by `use_shader`.
    pending: Option<Pipelines>,
    pipelines: Option<Pipelines>,
}

impl ParticleLayer {
    pub(crate) fn new(gpu: &Gpu) -> Self {
        Self {
            meshes: [
                // A streak of length 1 along x.
                Mesh::new(gpu, box_mesh(Vec3::new(0.5, 0.06, 0.06))),
                Mesh::new(gpu, shard_mesh()),
                Mesh::new(gpu, square_mesh()),
            ],
            instances: instance_buffer(gpu, "particle instances", MAX_PARTICLES),
            data: Vec::with_capacity(MAX_PARTICLES * FLOATS_PER_INSTANCE),
            counts: [0; 3],
            pending: None,
            pipelines: None,
        }
    }

    /// Builds the pipelines from the shader files as they are now, and keeps them aside.
    pub(crate) fn load_shader(&mut self, renderer: &SceneRenderer) -> Result<(), String> {
        let built = renderer.load_shader(Some(SHADER_FILE), |shader| {
            let layout = shader.layout("particle pipeline layout", &[]);
            let pipeline = |label, entry_points, blended| {
                shader.lit(&LitPipeline {
                    label,
                    layout: &layout,
                    entry_points,
                    buffers: &MESH_BUFFERS,
                    cull: None,
                    blended,
                })
            };
            Pipelines {
                solid: pipeline("particle pipeline", ("vs_main", "fs_particle"), false),
                dust: pipeline("dust pipeline", ("vs_dust", "fs_dust"), true),
            }
        })?;
        self.pending = Some(built);
        Ok(())
    }

    pub(crate) fn use_shader(&mut self) {
        if let Some(built) = self.pending.take() {
            self.pipelines = Some(built);
        }
    }

    /// Uploads the instances of the particles that live. Allocates nothing.
    pub(crate) fn prepare<'a>(
        &mut self,
        gpu: &Gpu,
        particles: impl Iterator<Item = (&'a Particle, ParticleShape, [f32; 4])> + Clone,
    ) {
        self.data.clear();
        for (shape, count) in SHAPES.into_iter().zip(&mut self.counts) {
            *count = 0;
            for (particle, _, colour) in particles.clone().filter(|p| p.1 == shape) {
                self.data
                    .extend_from_slice(&instance(particle, shape, colour));
                *count += 1;
            }
        }
        if !self.data.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.data));
        }
    }
}

fn instance(
    particle: &Particle,
    shape: ParticleShape,
    colour: [f32; 4],
) -> [f32; FLOATS_PER_INSTANCE] {
    let [r, g, b, a] = colour;
    let (scale, alpha) = match shape {
        // Longer the faster it flies.
        ParticleShape::Spark => {
            let stretch = (particle.velocity.length() * 0.3).clamp(0.4, 2.0);
            let length = particle.size * stretch;
            (Vec3::new(length, particle.size, particle.size), GLOW)
        }
        ParticleShape::Shard => (Vec3::splat(particle.size), a),
        ParticleShape::Dust => (Vec3::splat(particle.size), a),
    };
    let model = Mat4::from_scale_rotation_translation(scale, particle.rotation, particle.position);
    let mut data = [0.0; FLOATS_PER_INSTANCE];
    data[0..16].copy_from_slice(&model.to_cols_array());
    data[16..20].copy_from_slice(&[r, g, b, alpha]);
    data
}

/// An uneven flat tetrahedron of side about 1. Its normals are not read.
fn shard_mesh() -> (Vec<f32>, Vec<u32>) {
    let corners = [
        Vec3::new(0.6, -0.15, 0.0),
        Vec3::new(-0.4, -0.15, 0.45),
        Vec3::new(-0.3, -0.15, -0.5),
        Vec3::new(0.05, 0.25, 0.05),
    ];
    let mut vertices = Vec::with_capacity(corners.len() * FLOATS_PER_VERTEX);
    for corner in corners {
        vertices.extend_from_slice(&corner.to_array());
        vertices.extend_from_slice(&Vec3::Y.to_array());
    }
    (vertices, vec![0, 1, 2, 0, 3, 1, 1, 3, 2, 2, 3, 0])
}

/// A square from -1 to 1 in x and y, which `vs_dust` turns to the camera.
fn square_mesh() -> (Vec<f32>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(4 * FLOATS_PER_VERTEX);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        vertices.extend_from_slice(&[x, y, 0.0, 0.0, 0.0, 1.0]);
    }
    (vertices, vec![0, 1, 2, 0, 2, 3])
}

impl RenderLayer for ParticleLayer {
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, counted: &mut DrawCount) {
        let Some(pipelines) = &self.pipelines else {
            return;
        };
        // Particles cast no shadows.
        let (pipeline, shapes) = match stage {
            Stage::Opaque => (&pipelines.solid, 0..2),
            Stage::Transparent => (&pipelines.dust, 2..3),
            Stage::Shadow(_) => return,
        };
        let mut first: u32 = self.counts[..shapes.start].iter().sum();
        for index in shapes {
            let count = self.counts[index];
            if count > 0 {
                pass.set_pipeline(pipeline);
                pass.set_vertex_buffer(1, self.instances.slice(..));
                self.meshes[index].draw(pass, counted, first..first + count);
            }
            first += count;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::shader::ShaderSource;

    #[test]
    fn the_particle_shader_reads_after_the_scene_shader() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let files = super::super::shader_files(&assets, Some(SHADER_FILE));
        let source = ShaderSource::read(&files).expect("they are there");
        let shader = source.check().unwrap_or_else(|err| panic!("{err}"));
        for entry_point in ["vs_main", "fs_particle", "vs_dust", "fs_dust"] {
            assert!(shader.has_entry_point(entry_point), "{entry_point}");
        }
    }
}
