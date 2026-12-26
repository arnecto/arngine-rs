//! The models of a level: a `RenderLayer` of the engine's own. The GPU data of a file is made
//! once and its objects are drawn as instances of it, a draw call for each material. A file
//! that cannot be drawn is a striped box of the size that its objects have. With no model
//! in the level nothing is set or drawn. What bones move has pipelines and buffers of its own
//! (`skinning`), made when the first such model is shown. What is attached to a bone
//! (`scene::Attachments`) is drawn as a still model, or a run of its indices for a node of
//! it, from the same buffers and textures as the whole file.

use std::sync::Arc;

use glam::{Mat4, Vec3};

use super::mesh::{
    FLOATS_PER_INSTANCE, INSTANCE_LAYOUT, Mesh, VERTEX_LAYOUT, box_mesh, instance_buffer,
};
use super::skinning::{Poses, Skinning};
use super::{LitPipeline, RenderLayer, SceneRenderer, ShadowMap, Stage};
use crate::animation::{self, Animations};
use crate::gpu::Gpu;
use crate::log;
use crate::model_library::{Geometry, Loaded, ModelLibrary, Part, Slice};
use crate::model_object;
use crate::object::{ModelRef, Values};
use crate::rig::Placed;
use crate::scene::{Attachments, SceneObject, Seen, SeenIn};
use crate::stats::DrawCount;
use crate::texture::{self, ImageRgba8};
use crate::world::{ObjectId, World};

/// The file of the models' shader in `assets/shaders/`, joined after the scene's.
pub(crate) const SHADER_FILE: &str = "model.wgsl";

pub(super) const UV_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: (2 * size_of::<f32>()) as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![7 => Float32x2],
};

pub(super) struct Pipelines {
    pub(super) main: wgpu::RenderPipeline,
    pub(super) near_shadow: wgpu::RenderPipeline,
    pub(super) far_shadow: wgpu::RenderPipeline,
}

impl Pipelines {
    /// The one for a stage; `None` where no model is drawn.
    fn of(&self, stage: Stage) -> Option<&wgpu::RenderPipeline> {
        match stage {
            Stage::Shadow(ShadowMap::Near) => Some(&self.near_shadow),
            Stage::Shadow(ShadowMap::Far) => Some(&self.far_shadow),
            Stage::Opaque => Some(&self.main),
            Stage::Transparent => None,
        }
    }
}

/// The GPU data of one part.
struct GpuPart {
    mesh: Mesh,
    uvs: wgpu::Buffer,
    /// What moves each vertex; `None` in a part that no bone moves.
    influences: Option<wgpu::Buffer>,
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
    /// The objects: one for each of the ways to be seen that there was.
    whole: Vec<Whole>,
    /// What of the file is attached to bones: one for each node that was asked for, and each
    /// way to be seen.
    pieces: Vec<Piece>,
}

/// The objects of a file that are seen in the same.
struct Whole {
    instances: Instances,
    /// Of the instances, in their order, if the file has bones.
    poses: Option<Poses>,
}

/// A node of a file, or all of it, as it is drawn at bones.
struct Piece {
    part: Option<Arc<str>>,
    slices: Vec<Slice>,
    instances: Instances,
}

/// Instances that are drawn together.
struct Instances {
    seen: SeenIn,
    /// Those of the frame being prepared.
    data: Vec<f32>,
    buffer: wgpu::Buffer,
    capacity: usize,
    count: u32,
}

impl Instances {
    fn new(gpu: &Gpu, seen: SeenIn) -> Self {
        Self {
            seen,
            data: Vec::new(),
            buffer: instance_buffer(gpu, "model instances", 1),
            capacity: 1,
            count: 0,
        }
    }

    /// Adds one: where it is and the number for the fragment shader.
    fn push(&mut self, transform: Mat4, code: f32) {
        self.data.extend_from_slice(&transform.to_cols_array());
        self.data.extend_from_slice(&[1.0, 1.0, 1.0, code]);
    }

    /// Brings those of the frame into the buffer, which grows if it must.
    fn write(&mut self, gpu: &Gpu) {
        let count = self.data.len() / FLOATS_PER_INSTANCE;
        if count > self.capacity {
            self.capacity = count.next_power_of_two();
            self.buffer = instance_buffer(gpu, "model instances", self.capacity);
        }
        if count > 0 {
            gpu.queue
                .write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.data));
        }
        self.count = count as u32;
    }

    /// Whether there is something to draw in a stage.
    fn drawn_in(&self, stage: Stage) -> bool {
        self.count > 0 && is_seen(self.seen, stage)
    }
}

fn is_seen(seen: SeenIn, stage: Stage) -> bool {
    match seen {
        SeenIn::Both => true,
        SeenIn::Picture => !matches!(stage, Stage::Shadow(_)),
        SeenIn::Shadow => matches!(stage, Stage::Shadow(_)),
    }
}

pub(crate) struct ModelLayer {
    materials: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    slots: Vec<Slot>,
    /// Built by `load_shader`, put to use by `use_shader`.
    pending: Option<Pipelines>,
    pipelines: Option<Pipelines>,
    /// There once a skinned model was shown.
    skinning: Option<Skinning>,
    /// As the two above, for the skinned parts. Without them those are drawn as modelled.
    pending_skinned: Option<Pipelines>,
    skinned: Option<Pipelines>,
    /// Room to work out poses in.
    placed: Vec<Placed>,
    /// Room for where the things of one character are.
    held: Vec<Mat4>,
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
            skinning: None,
            pending_skinned: None,
            skinned: None,
            placed: Vec::new(),
            held: Vec::new(),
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
        // Both or neither: the shader of the models is part of the other.
        self.pending_skinned = match &self.skinning {
            Some(skinning) => Some(skinning.pipelines(renderer, &self.materials)?),
            None => None,
        };
        self.pending = Some(built);
        Ok(())
    }

    pub(crate) fn use_shader(&mut self) {
        if let Some(built) = self.pending.take() {
            self.pipelines = Some(built);
        }
        if let Some(built) = self.pending_skinned.take() {
            self.skinned = Some(built);
        }
    }

    /// Makes what skinned models are drawn with, for the first of them. If the shader is
    /// broken just then, they stay as modelled until it is mended and read again.
    fn begin_skinning(&mut self, renderer: &SceneRenderer) {
        let skinning = Skinning::new(renderer.gpu());
        match skinning.pipelines(renderer, &self.materials) {
            Ok(built) => self.skinned = Some(built),
            Err(error) => log::error("renderer", format_args!("{error}")),
        }
        self.skinning = Some(skinning);
    }

    /// Brings the instances up to date with `objects`, reading and uploading the files that
    /// are new. Those of `highlight` are shown as selected; skinned models are as `animations`
    /// has them now, those that play nothing as their file has them, each with what
    /// `attachments` puts at its bones, in what `seen` says. Allocates nothing once the files
    /// are there and the buffers are large enough.
    #[allow(
        clippy::too_many_arguments,
        reason = "each is a different part of the frame"
    )]
    pub(crate) fn prepare<'a>(
        &mut self,
        renderer: &SceneRenderer,
        library: &mut ModelLibrary,
        objects: impl Iterator<Item = &'a SceneObject>,
        world: &World,
        highlight: &[ObjectId],
        animations: &Animations,
        attachments: &Attachments,
        seen: &Seen,
    ) {
        let gpu = renderer.gpu();
        for slot in &mut self.slots {
            for whole in &mut slot.whole {
                whole.instances.data.clear();
                if let Some(poses) = &mut whole.poses {
                    poses.clear();
                }
            }
            for piece in &mut slot.pieces {
                piece.instances.data.clear();
            }
        }
        for object in objects {
            let values = &object.object.values;
            let Some(model) = values.model() else {
                continue;
            };
            let loaded = library.load(&model.path);
            let index = self.slot(renderer, &model.path, loaded);
            let rig = loaded.geometry.as_ref().ok();
            let rig = rig.and_then(|geometry| geometry.rig.as_ref());
            let slot = &mut self.slots[index];
            // Where its body is.
            let pose = world.solid_pose(object.id).unwrap_or(object.object.pose);
            let placed = transform(pose, values, slot.broken.then_some(model));
            let selected = u8::from(highlight.contains(&object.id));
            let code = f32::from(selected + 2 * u8::from(slot.broken));
            let seen = seen.of(object.id);
            let found = slot.whole.iter().position(|w| w.instances.seen == seen);
            let found = found.unwrap_or_else(|| {
                let skinning = rig.zip(self.skinning.as_ref());
                slot.whole.push(Whole {
                    instances: Instances::new(gpu, seen),
                    poses: skinning.map(|(rig, skinning)| skinning.poses(gpu, rig.joints())),
                });
                slot.whole.len() - 1
            });
            let whole = &mut slot.whole[found];
            whole.instances.push(placed, code);
            let Some(rig) = rig else {
                continue;
            };
            let attached = attachments.of(object.id);
            if whole.poses.is_none() && attached.is_empty() {
                continue;
            }
            let animated = animations.of(object.id);
            animation::place(animated, rig, rig.bones(), &mut self.placed);
            if let Some(poses) = &mut whole.poses {
                poses.add(rig, &self.placed);
            }
            self.held.clear();
            let bones = attached.iter().map(|thing| self.placed.get(thing.bone));
            let at = bones.map(|bone| placed * bone.map_or(Mat4::IDENTITY, |bone| bone.matrix));
            self.held.extend(at);
            for (number, thing) in attached.iter().enumerate() {
                let loaded = library.load(&thing.model);
                let index = self.slot(renderer, &thing.model, loaded);
                let part = thing.part.as_deref();
                let pieces = &mut self.slots[index].pieces;
                let found = pieces.iter().position(|piece| {
                    piece.part.as_deref() == part && piece.instances.seen == seen
                });
                let found = found.unwrap_or_else(|| {
                    let geometry = loaded.geometry.as_ref().ok();
                    let slices = geometry.and_then(|geometry| geometry.piece(part));
                    pieces.push(Piece {
                        part: thing.part.clone(),
                        slices: slices.unwrap_or_default(),
                        instances: Instances::new(gpu, seen),
                    });
                    pieces.len() - 1
                });
                let instances = &mut pieces[found].instances;
                instances.push(self.held[number], f32::from(selected));
            }
        }
        for slot in &mut self.slots {
            for piece in &mut slot.pieces {
                piece.instances.write(gpu);
            }
            for whole in &mut slot.whole {
                whole.instances.write(gpu);
                if whole.instances.count == 0 {
                    continue;
                }
                if let (Some(poses), Some(skinning)) = (&mut whole.poses, &self.skinning) {
                    poses.write(gpu, skinning);
                }
            }
        }
    }

    /// The number of the slot of the file at `path`, which `loaded` is, made or made anew
    /// if it is not up to date. A file has one, so its buffers and textures are made once.
    fn slot(&mut self, renderer: &SceneRenderer, path: &Arc<str>, loaded: &Loaded) -> usize {
        let gpu = renderer.gpu();
        let geometry = loaded.geometry.as_ref().ok();
        let rig = geometry.and_then(|geometry| geometry.rig.as_ref());
        if rig.is_some() && self.skinning.is_none() {
            self.begin_skinning(renderer);
        }
        let found = self.slots.iter().position(|slot| slot.path == *path);
        if let Some(index) = found
            && self.slots[index].serial == loaded.serial
        {
            return index;
        }
        let parts = self.upload(gpu, geometry);
        let slot = Slot {
            path: path.clone(),
            serial: loaded.serial,
            broken: geometry.is_none(),
            parts,
            whole: Vec::new(),
            pieces: Vec::new(),
        };
        match found {
            // Files are read again between two frames, so it has no instances yet.
            Some(index) => {
                self.slots[index] = slot;
                index
            }
            None => {
                self.slots.push(slot);
                self.slots.len() - 1
            }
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
                uvs: vertex_buffer(gpu, bytemuck::cast_slice(&uvs)),
                influences: None,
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
            uvs: vertex_buffer(gpu, bytemuck::cast_slice(&part.uvs)),
            influences: (!part.influences.is_empty()).then(|| vertex_buffer(gpu, &part.influences)),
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

/// Vertex data beside that of the mesh.
fn vertex_buffer(gpu: &Gpu, data: &[u8]) -> wgpu::Buffer {
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("model vertices"),
        size: data.len() as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue.write_buffer(&buffer, 0, data);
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
        let Some(still) = self.pipelines.as_ref().and_then(|all| all.of(stage)) else {
            return;
        };
        let skinned = self.skinned.as_ref().and_then(|all| all.of(stage));
        let textured = stage == Stage::Opaque;
        // Which of the two is set.
        let mut set = None;
        for slot in &self.slots {
            let pieces = slot.pieces.iter();
            for piece in pieces.filter(|piece| piece.instances.drawn_in(stage)) {
                if set.replace(false) != Some(false) {
                    pass.set_pipeline(still);
                }
                pass.set_vertex_buffer(1, piece.instances.buffer.slice(..));
                for slice in &piece.slices {
                    let Some(part) = slot.parts.get(slice.part) else {
                        continue;
                    };
                    if textured {
                        pass.set_bind_group(2, &part.material, &[]);
                        pass.set_vertex_buffer(2, part.uvs.slice(..));
                    }
                    let indices = slice.indices.clone();
                    let count = piece.instances.count;
                    part.mesh.draw_indices(pass, counted, indices, 0..count);
                }
            }
            let whole = slot.whole.iter();
            for whole in whole.filter(|whole| whole.instances.drawn_in(stage)) {
                let instances = &whole.instances;
                let bending = whole.poses.as_ref().zip(skinned);
                let bends = bending.is_some();
                let parts = |bent: bool| {
                    let is_bent = move |part: &GpuPart| bends && part.influences.is_some();
                    slot.parts.iter().filter(move |part| is_bent(part) == bent)
                };
                if parts(false).next().is_some() {
                    if set.replace(false) != Some(false) {
                        pass.set_pipeline(still);
                    }
                    pass.set_vertex_buffer(1, instances.buffer.slice(..));
                }
                for part in parts(false) {
                    if textured {
                        pass.set_bind_group(2, &part.material, &[]);
                        pass.set_vertex_buffer(2, part.uvs.slice(..));
                    }
                    part.mesh.draw(pass, counted, 0..instances.count);
                }
                let Some((poses, pipeline)) = bending else {
                    continue;
                };
                if set.replace(true) != Some(true) {
                    pass.set_pipeline(pipeline);
                }
                for (drawn, group) in poses.draws(instances.count as usize) {
                    // The shader counts the instances of a draw from 0.
                    let bytes = FLOATS_PER_INSTANCE * size_of::<f32>();
                    let first = (drawn.start * bytes) as wgpu::BufferAddress;
                    pass.set_vertex_buffer(1, instances.buffer.slice(first..));
                    pass.set_bind_group(3, group, &[]);
                    for part in parts(true) {
                        if let Some(influences) = &part.influences {
                            pass.set_vertex_buffer(2, influences.slice(..));
                        }
                        if textured {
                            pass.set_bind_group(2, &part.material, &[]);
                            pass.set_vertex_buffer(3, part.uvs.slice(..));
                        }
                        part.mesh.draw(pass, counted, 0..drawn.len() as u32);
                    }
                }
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
    fn a_shadow_can_be_seen_without_its_thing_and_the_other_way_round() {
        let stages = [
            Stage::Shadow(ShadowMap::Near),
            Stage::Shadow(ShadowMap::Far),
            Stage::Opaque,
        ];
        let seen = |seen| stages.map(|stage| is_seen(seen, stage));
        assert_eq!(seen(SeenIn::Both), [true, true, true]);
        assert_eq!(seen(SeenIn::Picture), [false, false, true]);
        assert_eq!(seen(SeenIn::Shadow), [true, true, false]);
    }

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
