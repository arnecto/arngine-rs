//! The models of a level: a `RenderLayer` of the engine's own. The GPU data of a file is made
//! once and its objects are drawn as instances of it, a draw call for each material. A file
//! that cannot be drawn is a striped box of the size that its objects have. With no model
//! in the level nothing is set or drawn.

use std::sync::Arc;

use glam::{Mat4, Vec3};

use super::mesh::{
    FLOATS_PER_INSTANCE, INSTANCE_LAYOUT, Mesh, VERTEX_LAYOUT, box_mesh, instance_buffer,
};
use super::{LitPipeline, RenderLayer, SceneRenderer, ShadowMap, Stage};
use crate::gpu::Gpu;
use crate::model_library::{Geometry, ModelLibrary, Part};
use crate::model_object;
use crate::object::{ModelRef, Values};
use crate::scene::SceneObject;
use crate::stats::DrawCount;
use crate::texture::{self, ImageRgba8};
use crate::world::{ObjectId, World};

/// The file of the models' shader in `assets/shaders/`, joined after the scene's.
pub(crate) const SHADER_FILE: &str = "model.wgsl";

const UV_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: (2 * size_of::<f32>()) as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![7 => Float32x2],
};

struct Pipelines {
    main: wgpu::RenderPipeline,
    near_shadow: wgpu::RenderPipeline,
    far_shadow: wgpu::RenderPipeline,
}

/// The GPU data of one part.
struct GpuPart {
    mesh: Mesh,
    uvs: wgpu::Buffer,
    material: wgpu::BindGroup,
}

/// One file and the objects of this frame that show it.
struct Slot {
    path: Arc<str>,
    /// `Loaded::serial` of what `parts` were made of.
    serial: u64,
    /// The file cannot be drawn: `parts` is the box.
    broken: bool,
    parts: Vec<GpuPart>,
    /// The instances of the frame being prepared.
    data: Vec<f32>,
    instances: wgpu::Buffer,
    capacity: usize,
    count: u32,
}

pub(crate) struct ModelLayer {
    materials: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    slots: Vec<Slot>,
    /// Built by `load_shader`, put to use by `use_shader`.
    pending: Option<Pipelines>,
    pipelines: Option<Pipelines>,
}

impl ModelLayer {
    pub(crate) fn new(gpu: &Gpu) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let materials = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model material layout"),
                entries: &[
                    entry(
                        0,
                        wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                    ),
                    entry(
                        1,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    ),
                    entry(
                        2,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                ],
            });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("model sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self {
            materials,
            sampler,
            slots: Vec::new(),
            pending: None,
            pipelines: None,
        }
    }

    /// Builds the pipelines from the shader files as they are now, and keeps them aside.
    pub(crate) fn load_shader(&mut self, renderer: &SceneRenderer) -> Result<(), String> {
        let built = renderer.load_shader(Some(SHADER_FILE), |shader| {
            let layout = shader.layout("model pipeline layout", &[&self.materials]);
            Pipelines {
                main: shader.lit(&LitPipeline {
                    label: "model pipeline",
                    layout: &layout,
                    entry_points: ("vs_model", "fs_model"),
                    buffers: &[Some(VERTEX_LAYOUT), Some(INSTANCE_LAYOUT), Some(UV_LAYOUT)],
                    cull: None,
                    blended: false,
                }),
                near_shadow: shader.shadow("model shadow pipeline", ShadowMap::Near, None),
                far_shadow: shader.shadow("model far shadow pipeline", ShadowMap::Far, None),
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

    /// Brings the instances up to date with `objects`, reading and uploading the files that
    /// are new. `highlight` is shown as selected. Allocates nothing once the files
    /// are there and the buffers are large enough.
    pub(crate) fn prepare(
        &mut self,
        gpu: &Gpu,
        library: &mut ModelLibrary,
        objects: &[SceneObject],
        world: &World,
        highlight: Option<ObjectId>,
    ) {
        for slot in &mut self.slots {
            slot.data.clear();
        }
        for (at, object) in objects.iter().enumerate() {
            let values = &object.object.values;
            let Some(model) = values.model() else {
                continue;
            };
            let loaded = library.load(&model.path);
            let found = self.slots.iter().position(|slot| slot.path == model.path);
            let index = match found {
                Some(index) if self.slots[index].serial == loaded.serial => index,
                _ => {
                    let geometry = loaded.geometry.as_ref().ok();
                    let parts = self.upload(gpu, geometry);
                    let slot = Slot {
                        path: model.path.clone(),
                        serial: loaded.serial,
                        broken: geometry.is_none(),
                        parts,
                        data: Vec::new(),
                        instances: instance_buffer(gpu, "model instances", 1),
                        capacity: 1,
                        count: 0,
                    };
                    match found {
                        // The instances of this frame stay.
                        Some(index) => {
                            let data = std::mem::take(&mut self.slots[index].data);
                            self.slots[index] = Slot { data, ..slot };
                            index
                        }
                        None => {
                            self.slots.push(slot);
                            self.slots.len() - 1
                        }
                    }
                }
            };
            let slot = &mut self.slots[index];
            // Where its body is; the solids are in the order of the models.
            let body = world.solids().get(at).filter(|s| s.id() == object.id);
            let pose = body.map_or(object.object.pose, |body| body.pose());
            let transform = transform(pose, values, slot.broken.then_some(model));
            let code =
                f32::from(u8::from(highlight == Some(object.id)) + 2 * u8::from(slot.broken));
            slot.data.extend_from_slice(&transform.to_cols_array());
            slot.data.extend_from_slice(&[1.0, 1.0, 1.0, code]);
        }
        for slot in &mut self.slots {
            let count = slot.data.len() / FLOATS_PER_INSTANCE;
            slot.count = count as u32;
            if count == 0 {
                continue;
            }
            if count > slot.capacity {
                slot.capacity = count.next_power_of_two();
                slot.instances = instance_buffer(gpu, "model instances", slot.capacity);
            }
            gpu.queue
                .write_buffer(&slot.instances, 0, bytemuck::cast_slice(&slot.data));
        }
    }

    /// The GPU data of a model; without one, of the box that stands for it.
    fn upload(&self, gpu: &Gpu, geometry: Option<&Geometry>) -> Vec<GpuPart> {
        let white = texture_view(gpu, &ImageRgba8::white());
        let Some(geometry) = geometry else {
            let (vertices, indices) = box_mesh(Vec3::ONE);
            let uvs = vec![0.0; vertices.len() / 3];
            return vec![GpuPart {
                mesh: Mesh::new(gpu, (vertices, indices)),
                uvs: vertex_buffer(gpu, &uvs),
                material: self.material(gpu, [1.0; 4], &white),
            }];
        };
        let views: Vec<_> = geometry
            .images
            .iter()
            .map(|image| texture_view(gpu, image))
            .collect();
        let part = |part: &Part| GpuPart {
            mesh: Mesh::new(gpu, (part.vertices.clone(), part.indices.clone())),
            uvs: vertex_buffer(gpu, &part.uvs),
            material: self.material(
                gpu,
                part.colour,
                part.image.and_then(|i| views.get(i)).unwrap_or(&white),
            ),
        };
        geometry.parts.iter().map(part).collect()
    }

    fn material(&self, gpu: &Gpu, colour: [f32; 4], view: &wgpu::TextureView) -> wgpu::BindGroup {
        let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model material"),
            size: size_of_val(&colour) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&uniform, 0, bytemuck::cast_slice(&colour));
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model material bind group"),
            layout: &self.materials,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

/// From the mesh of an object to the world: its place, turn and size. The box that stands
/// for `broken` (from -1 to 1) is also brought to the box of the model.
fn transform(pose: crate::base::Pose, values: &Values, broken: Option<&ModelRef>) -> Mat4 {
    let size = Vec3::splat(model_object::scale(values));
    let placed = Mat4::from_scale_rotation_translation(size, pose.rotation, pose.position);
    let Some(model) = broken else {
        return placed;
    };
    let [low, high] = model.bounds;
    // A flat box keeps a little thickness, so that its normals stay.
    let half = ((high - low) * 0.5).max(Vec3::splat(0.01));
    placed * Mat4::from_translation((low + high) * 0.5) * Mat4::from_scale(half)
}

fn vertex_buffer(gpu: &Gpu, data: &[f32]) -> wgpu::Buffer {
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("model texture coordinates"),
        size: size_of_val(data) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue
        .write_buffer(&buffer, 0, bytemuck::cast_slice(data));
    buffer
}

/// A base colour texture (sRGB) with its mip chain. The sizes that the loader lets through
/// are within the limits of the device.
fn texture_view(gpu: &Gpu, image: &ImageRgba8) -> wgpu::TextureView {
    let chain = texture::mip_chain(image);
    let size = |image: &ImageRgba8| wgpu::Extent3d {
        width: image.width,
        height: image.height,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("model base colour"),
        size: size(image),
        mip_level_count: chain.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, mip) in chain.iter().enumerate() {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &mip.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * mip.width),
                rows_per_image: Some(mip.height),
            },
            size(mip),
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

impl RenderLayer for ModelLayer {
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, counted: &mut DrawCount) {
        let Some(pipelines) = &self.pipelines else {
            return;
        };
        let (pipeline, textured) = match stage {
            Stage::Shadow(ShadowMap::Near) => (&pipelines.near_shadow, false),
            Stage::Shadow(ShadowMap::Far) => (&pipelines.far_shadow, false),
            Stage::Opaque => (&pipelines.main, true),
            Stage::Transparent => return,
        };
        let mut set = false;
        for slot in self.slots.iter().filter(|slot| slot.count > 0) {
            if !std::mem::replace(&mut set, true) {
                pass.set_pipeline(pipeline);
            }
            pass.set_vertex_buffer(1, slot.instances.slice(..));
            for part in &slot.parts {
                if textured {
                    pass.set_bind_group(2, &part.material, &[]);
                    pass.set_vertex_buffer(2, part.uvs.slice(..));
                }
                part.mesh.draw(pass, counted, 0..slot.count);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::render::shader_files;
    use crate::shader::ShaderSource;

    #[test]
    fn the_model_shader_joins_the_scene_shader() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let files = shader_files(&assets, Some(SHADER_FILE));
        let shader = ShaderSource::read(&files)
            .expect("they are there")
            .check()
            .unwrap_or_else(|err| panic!("{err}"));
        for entry_point in ["vs_model", "fs_model", "vs_shadow", "vs_shadow_far"] {
            assert!(shader.has_entry_point(entry_point), "{entry_point}");
        }
    }
}
