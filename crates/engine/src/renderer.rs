//! GPU renderer (slice spec section 3.2, milestone 2 shadows): surface, depth buffer,
//! one lit mesh drawn instanced for every entity, camera orbiting by simulation time,
//! and a depth-only shadow pass for the directional light.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Vec3, camera};
use winit::window::Window;

use crate::assets::{self, MeshData, TextureLoad};
use crate::gpu::{self, CLEAR_COLOR, DEPTH_FORMAT, Gpu};
use crate::shadow::{self, DEFAULT_SHADOW_MAP_SIZE};
use crate::sim::{Position, Scale, Simulation, Tint};
use crate::texture::{self, ImageRgba8};

/// Vertical field of view of the camera, in degrees.
const FOV_Y_DEGREES: f32 = 60.0;
/// Camera distance from the origin (spec 3.5: orbit radius 150).
const CAMERA_DISTANCE: f32 = 150.0;
/// Near and far clip planes. The far plane covers the camera distance plus the cube's
/// half diagonal (about 87) plus the largest sphere radius, with margin.
const NEAR_PLANE: f32 = 0.5;
const FAR_PLANE: f32 = 400.0;
/// Camera height angle above the horizon, in degrees.
const CAMERA_ELEVATION_DEGREES: f32 = 20.0;
/// Camera orbit speed around the Y axis, in degrees per second of simulation time.
const ORBIT_DEGREES_PER_SECOND: f32 = 10.0;
/// Direction from the surface towards the light (normalised in the shader).
pub(crate) const LIGHT_DIRECTION: [f32; 3] = [0.5, 0.8, 0.4];
/// Constant ambient light intensity.
pub(crate) const AMBIENT: f32 = 0.12;

/// Floats per vertex: position (3) + normal (3) + texture coordinates (2).
const FLOATS_PER_VERTEX: usize = 8;
/// Format of the base-colour texture: 8-bit RGBA, colour channels sRGB-encoded.
const BASE_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Floats per instance: position (3) + scale (1) + tint (3).
const FLOATS_PER_INSTANCE: usize = 7;
/// Floats in the uniform block: view_proj (16) + light_dir (4) + base_color (4)
/// + ambient (4) + light_view_proj (16) + shadow parameters (4). Mirrors `Uniforms`
///   in `mesh.wgsl`; every member is 16-byte aligned there, so the layout has no
///   padding.
const UNIFORM_FLOATS: usize = 48;
/// Renderer settings from the command line.
#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    /// Prefer a non-vsync present mode (Immediate, then Mailbox, else Fifo).
    pub no_vsync: bool,
    /// Skip the shadow pass and the shadow lookup (every fragment fully lit).
    pub no_shadows: bool,
    /// Side length of the square shadow map, in texels.
    pub shadow_size: u32,
    /// Use the 1 x 1 white texture instead of the mesh's base-colour texture.
    pub no_textures: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            no_vsync: false,
            no_shadows: false,
            shadow_size: DEFAULT_SHADOW_MAP_SIZE,
            no_textures: false,
        }
    }
}

/// The two pipelines built from `mesh.wgsl`; always replaced together.
struct Pipelines {
    main: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
}

/// Bind group layouts the pipelines are built against.
struct Layouts {
    /// Group 0: the uniform block (both passes).
    uniforms: wgpu::BindGroupLayout,
    /// Group 1 (main pass only): shadow map, comparison sampler, base-colour texture
    /// and its sampler.
    material: wgpu::BindGroupLayout,
}

/// Vertex/index buffers of the loaded mesh.
struct MeshGpu {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    base_color: [f32; 4],
}

pub struct Renderer {
    gpu: Gpu,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Shadow map depth target; its size never depends on the window.
    shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    /// Current base-colour texture (or the 1 x 1 white texture).
    base_color_view: wgpu::TextureView,
    /// Trilinear, repeating sampler for the base-colour texture; created once.
    base_color_sampler: wgpu::Sampler,
    /// Group 1 of the main pass; recreated whenever the base-colour texture changes.
    material_bind_group: wgpu::BindGroup,
    no_textures: bool,
    shadows_enabled: bool,
    /// Normal offset of the shadow lookup, in world units.
    shadow_normal_offset: f32,
    /// `None` when the shader is missing or invalid; the mesh is then not drawn.
    pipelines: Option<Pipelines>,
    /// `None` when the mesh could not be loaded; nothing is drawn then.
    mesh: Option<MeshGpu>,
    /// Per-instance vertex buffer, `instance_capacity` instances large.
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    /// CPU staging for instance data, reused every frame to avoid allocation.
    instance_data: Vec<f32>,
    /// Kept so the pipelines can be rebuilt when the shader is hot reloaded.
    layouts: Layouts,
    /// `None` when no `assets` directory was found; reloads then fail with an error.
    assets_dir: Option<PathBuf>,
}

impl Renderer {
    /// Creates the GPU device, configures the window surface and loads the assets.
    /// Asset problems are logged to stderr and never fail construction.
    pub fn new(
        window: Arc<Window>,
        options: RenderOptions,
        instance_capacity: usize,
        assets_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        let gpu = Gpu::new(window, options.no_vsync)?;
        let (device, queue) = (&gpu.device, &gpu.queue);
        let shadows_enabled = !options.no_shadows;
        let (shadow_view, shadow_size) =
            gpu.create_shadow_map(shadows_enabled, options.shadow_size)?;
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: (UNIFORM_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("uniform layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("uniform bind group"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shadow_sampler = gpu::create_shadow_sampler(device);
        let base_color_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("base colour sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let layouts = Layouts {
            uniforms: uniform_layout,
            material: material_layout,
        };

        let instance_capacity = instance_capacity.max(1);
        let instance_buffer = create_instance_buffer(device, instance_capacity);

        let no_textures = options.no_textures;
        let mut texture = None;
        let mesh = assets_dir
            .as_deref()
            .and_then(|dir| match load_mesh(device, queue, dir) {
                Ok((mesh, texture_load)) => {
                    texture = image_to_use(texture_load, no_textures);
                    Some(mesh)
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    None
                }
            });
        // A failed texture falls back to white at startup.
        let base_color_view = match texture
            .as_ref()
            .map(|image| create_base_color_view(device, queue, image))
        {
            Some(Ok(view)) => view,
            Some(Err(err)) => {
                eprintln!("error: {err}");
                white_view(device, queue)?
            }
            None => white_view(device, queue)?,
        };
        let material_bind_group = create_material_bind_group(
            device,
            &layouts.material,
            &shadow_view,
            &shadow_sampler,
            &base_color_view,
            &base_color_sampler,
        );
        let pipelines = assets_dir.as_deref().and_then(|dir| {
            match build_pipelines(
                device,
                &layouts,
                gpu.config.format,
                &shader_path(dir),
                shadows_enabled,
            ) {
                Ok(pipelines) => Some(pipelines),
                Err(err) => {
                    eprintln!("error: {err}");
                    None
                }
            }
        });

        Ok(Self {
            gpu,
            uniform_buffer,
            bind_group,
            shadow_view,
            shadow_sampler,
            base_color_view,
            base_color_sampler,
            material_bind_group,
            no_textures,
            shadows_enabled,
            shadow_normal_offset: shadow::NORMAL_OFFSET_TEXELS
                * shadow::texel_world_size(shadow_size),
            pipelines,
            mesh,
            instance_buffer,
            instance_capacity,
            instance_data: Vec::with_capacity(instance_capacity * FLOATS_PER_INSTANCE),
            layouts,
            assets_dir,
        })
    }

    pub fn gpu_mut(&mut self) -> &mut Gpu {
        &mut self.gpu
    }

    /// Whether there is what it takes to draw the scene.
    pub fn ready(&self) -> bool {
        self.pipelines.is_some() && self.mesh.is_some()
    }

    /// Reconfigures the surface and depth buffer after a window resize.
    /// Zero sizes (minimized) are ignored.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
    }

    /// Writes the camera, light and material uniforms for simulation time `sim_time`.
    fn update_uniforms(&self, width: u32, height: u32, base_color: [f32; 4], sim_time: f32) {
        let angle = (sim_time * ORBIT_DEGREES_PER_SECOND).to_radians();
        let elevation = CAMERA_ELEVATION_DEGREES.to_radians();
        let eye = Vec3::new(
            CAMERA_DISTANCE * elevation.cos() * angle.cos(),
            CAMERA_DISTANCE * elevation.sin(),
            CAMERA_DISTANCE * elevation.cos() * angle.sin(),
        );
        let view = camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let aspect = width as f32 / height.max(1) as f32;
        let projection = camera::rh::proj::directx::perspective(
            FOV_Y_DEGREES.to_radians(),
            aspect,
            NEAR_PLANE,
            FAR_PLANE,
        );
        let view_proj = projection * view;

        let mut data = [0.0_f32; UNIFORM_FLOATS];
        data[0..16].copy_from_slice(&view_proj.to_cols_array());
        data[16..19].copy_from_slice(&LIGHT_DIRECTION);
        data[20..24].copy_from_slice(&base_color);
        data[24] = AMBIENT;
        let light_view_proj = shadow::light_view_proj(Vec3::from(LIGHT_DIRECTION));
        data[28..44].copy_from_slice(&light_view_proj.to_cols_array());

        data[45] = self.shadow_normal_offset;
        data[46] = shadow::DEPTH_BIAS;
        self.gpu
            .queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&data));
    }

    /// Rebuilds both render pipelines (main and shadow) from the shader file on disk
    /// (hot reload). On any error the previous pipelines stay in use and the error is
    /// returned.
    pub fn reload_shader(&mut self) -> Result<(), String> {
        let dir = self
            .assets_dir
            .as_deref()
            .ok_or("no `assets` directory; cannot reload the shader")?;
        let pipelines = build_pipelines(
            &self.gpu.device,
            &self.layouts,
            self.gpu.config.format,
            &shader_path(dir),
            self.shadows_enabled,
        )?;
        self.pipelines = Some(pipelines);
        Ok(())
    }

    /// Reloads the glTF mesh and recreates its vertex and index buffers (hot reload),
    /// together with the base-colour texture its material references. The instance
    /// buffer is untouched. On a mesh error the previous mesh and texture stay in use
    /// and the error is returned. When only the texture fails, the new mesh is used,
    /// the previous texture stays, and the texture error is returned as `Ok(Some(..))`.
    pub fn reload_mesh(&mut self) -> Result<Option<String>, String> {
        let dir = self
            .assets_dir
            .as_deref()
            .ok_or("no `assets` directory; cannot reload the mesh")?;
        let (mesh, texture_load) = load_mesh(&self.gpu.device, &self.gpu.queue, dir)?;
        self.mesh = Some(mesh);
        let texture_error = match texture_load {
            TextureLoad::Failed(err) if !self.no_textures => Some(err),
            other => {
                let image = image_to_use(other, self.no_textures).unwrap_or_else(ImageRgba8::white);
                self.set_base_color(&image).err()
            }
        };
        Ok(texture_error)
    }

    /// Reloads only the base-colour texture of the glTF mesh (hot reload of an image
    /// file). On any error the previous texture stays in use and the error is
    /// returned. Returns `Ok(false)` without loading anything when textures are
    /// disabled.
    pub fn reload_texture(&mut self) -> Result<bool, String> {
        if self.no_textures {
            return Ok(false);
        }
        let dir = self
            .assets_dir
            .as_deref()
            .ok_or("no `assets` directory; cannot reload the texture")?;
        let image = assets::load_base_color_texture(&mesh_path(dir))?;
        self.set_base_color(&image.unwrap_or_else(ImageRgba8::white))?;
        Ok(true)
    }

    /// Uploads `image` with its mip chain and rebinds it. On error nothing changes.
    fn set_base_color(&mut self, image: &ImageRgba8) -> Result<(), String> {
        let view = create_base_color_view(&self.gpu.device, &self.gpu.queue, image)?;
        self.material_bind_group = create_material_bind_group(
            &self.gpu.device,
            &self.layouts.material,
            &self.shadow_view,
            &self.shadow_sampler,
            &view,
            &self.base_color_sampler,
        );
        self.base_color_view = view;
        Ok(())
    }

    /// Copies position, scale and tint of every entity into the instance buffer.
    /// Returns the number of instances written. No interpolation between ticks.
    fn update_instances(&mut self, sim: &Simulation) -> u32 {
        self.instance_data.clear();
        for (position, scale, tint) in sim.world.query::<(&Position, &Scale, &Tint)>().iter() {
            self.instance_data.extend_from_slice(&position.0.to_array());
            self.instance_data.push(scale.0);
            self.instance_data.extend_from_slice(&tint.0.to_array());
        }
        let count = self.instance_data.len() / FLOATS_PER_INSTANCE;
        if count > self.instance_capacity {
            // Grow only when the entity count rises; not expected in the slice.
            self.instance_capacity = count;
            self.instance_buffer = create_instance_buffer(&self.gpu.device, count);
        }
        if count > 0 {
            self.gpu.queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&self.instance_data),
            );
        }
        count as u32
    }

    /// Renders one frame of `sim`. Skips the frame when the surface is temporarily
    /// unavailable.
    pub fn render(&mut self, sim: &Simulation) {
        let Some(frame) = self.gpu.acquire() else {
            return;
        };
        let frame_size = (
            frame.texture.texture.width(),
            frame.texture.texture.height(),
        );
        if let Some(mesh) = &self.mesh {
            self.update_uniforms(frame_size.0, frame_size.1, mesh.base_color, sim.time());
        }
        let instance_count = self.update_instances(sim);
        let view = frame
            .texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if self.shadows_enabled
            && let (Some(pipelines), Some(mesh)) = (&self.pipelines, &self.mesh)
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipelines.shadow);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            // One draw call for all entities, as in the main pass.
            pass.draw_indexed(0..mesh.index_count, 0, 0..instance_count);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.gpu.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let (Some(pipelines), Some(mesh)) = (&self.pipelines, &self.mesh) {
                pass.set_pipeline(&pipelines.main);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_bind_group(1, &self.material_bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                // One draw call for all entities (spec 3.2).
                pass.draw_indexed(0..mesh.index_count, 0, 0..instance_count);
            }
        }
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.present(frame);
    }
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: (capacity * FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn shader_path(assets_dir: &Path) -> PathBuf {
    assets_dir.join("shaders").join("mesh.wgsl")
}

fn mesh_path(assets_dir: &Path) -> PathBuf {
    assets_dir.join("meshes").join("slice.gltf")
}

/// The image the renderer should show for a loaded mesh: `None` means white.
/// A failed texture is logged here (startup path) and also means white.
fn image_to_use(texture_load: TextureLoad, no_textures: bool) -> Option<ImageRgba8> {
    if no_textures {
        return None;
    }
    match texture_load {
        TextureLoad::Loaded(image) => Some(image),
        TextureLoad::None => None,
        TextureLoad::Failed(err) => {
            eprintln!("error: {err}; using a white texture");
            None
        }
    }
}

fn white_view(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<wgpu::TextureView, String> {
    create_base_color_view(device, queue, &ImageRgba8::white())
}

/// Creates the base-colour texture (`Rgba8UnormSrgb`) with its full mip chain,
/// generated on the CPU, and uploads every level.
fn create_base_color_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &ImageRgba8,
) -> Result<wgpu::TextureView, String> {
    let max = device.limits().max_texture_dimension_2d;
    if image.width == 0 || image.height == 0 || image.width > max || image.height > max {
        return Err(format!(
            "texture size {}x{} is outside the supported range 1..={max}",
            image.width, image.height
        ));
    }
    let chain = texture::mip_chain(image);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("base colour"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: chain.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: BASE_COLOR_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, mip) in chain.iter().enumerate() {
        queue.write_texture(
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
            wgpu::Extent3d {
                width: mip.width,
                height: mip.height,
                depth_or_array_layers: 1,
            },
        );
    }
    Ok(texture.create_view(&wgpu::TextureViewDescriptor::default()))
}

fn create_material_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shadow_view: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
    base_color_view: &wgpu::TextureView,
    base_color_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("material bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(base_color_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(base_color_sampler),
            },
        ],
    })
}

/// Loads `meshes/slice.gltf` and uploads its geometry to GPU buffers. The material's
/// base-colour texture is returned as loaded (CPU side); uploading it is up to the
/// caller.
fn load_mesh(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets_dir: &Path,
) -> Result<(MeshGpu, TextureLoad), String> {
    let MeshData {
        positions,
        normals,
        uvs,
        indices,
        base_color,
        base_color_texture,
    } = assets::load_gltf(&mesh_path(assets_dir))?;

    let mut vertices = Vec::with_capacity(positions.len() * FLOATS_PER_VERTEX);
    for ((position, normal), uv) in positions.iter().zip(&normals).zip(&uvs) {
        vertices.extend_from_slice(position);
        vertices.extend_from_slice(normal);
        vertices.extend_from_slice(uv);
    }
    let vertex_bytes: &[u8] = bytemuck::cast_slice(&vertices);
    let index_bytes: &[u8] = bytemuck::cast_slice(&indices);

    let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mesh vertices"),
        size: vertex_bytes.len() as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("mesh indices"),
        size: index_bytes.len() as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&vertex_buffer, 0, vertex_bytes);
    queue.write_buffer(&index_buffer, 0, index_bytes);
    let mesh = MeshGpu {
        vertex_buffer,
        index_buffer,
        index_count: indices.len() as u32,
        base_color,
    };
    Ok((mesh, base_color_texture))
}

/// Reads the shader from disk and builds both render pipelines: the main pipeline
/// (`vs_main` + `fs_main`) and the depth-only shadow pipeline (`vs_shadow`). Shader
/// or pipeline validation errors are captured in an error scope and returned, never
/// panicked on; either both pipelines are returned or neither.
fn build_pipelines(
    device: &wgpu::Device,
    layouts: &Layouts,
    surface_format: wgpu::TextureFormat,
    shader_file: &Path,
    shadows_enabled: bool,
) -> Result<Pipelines, String> {
    let source = std::fs::read_to_string(shader_file)
        .map_err(|e| format!("cannot read shader {}: {e}", shader_file.display()))?;

    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("mesh shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("mesh pipeline layout"),
        bind_group_layouts: &[Some(&layouts.uniforms), Some(&layouts.material)],
        immediate_size: 0,
    });
    // The shadow pass renders into the shadow map, so it must not bind it.
    let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("shadow pipeline layout"),
        bind_group_layouts: &[Some(&layouts.uniforms)],
        immediate_size: 0,
    });
    let buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: (FLOATS_PER_VERTEX * size_of::<f32>()) as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 5 => Float32x2],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: (FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                2 => Float32x3,
                3 => Float32,
                4 => Float32x3
            ],
        }),
    ];
    let primitive = wgpu::PrimitiveState {
        cull_mode: Some(wgpu::Face::Back),
        ..Default::default()
    };
    let depth_stencil = wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    };
    // Only override when disabling: the shader's default is `SHADOWS = true`.
    let fragment_constants: &[(&str, f64)] = if shadows_enabled {
        &[]
    } else {
        &[("SHADOWS", 0.0)]
    };
    let main = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mesh pipeline"),
        layout: Some(&main_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &buffers,
        },
        primitive,
        depth_stencil: Some(depth_stencil.clone()),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: fragment_constants,
                ..Default::default()
            },
            targets: &[Some(surface_format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shadow pipeline"),
        layout: Some(&shadow_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_shadow"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &buffers,
        },
        primitive,
        depth_stencil: Some(depth_stencil),
        multisample: wgpu::MultisampleState::default(),
        // Depth only: no colour targets, no fragment stage.
        fragment: None,
        multiview_mask: None,
        cache: None,
    });
    gpu::check_shader(scope, &module, shader_file)?;
    Ok(Pipelines { main, shadow })
}
