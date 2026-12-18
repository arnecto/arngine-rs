//! GPU renderer (slice spec section 3.2): surface, depth buffer, one lit mesh, orbiting camera.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use glam::{Mat4, Vec3, camera};
use winit::window::Window;

use crate::assets::{self, MeshData};

/// Background clear colour from the spec: dark grey (0.05, 0.05, 0.08).
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.05,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Vertical field of view of the camera, in degrees.
const FOV_Y_DEGREES: f32 = 60.0;
/// Camera distance from the origin; frames a radius-1 sphere with some margin.
const CAMERA_DISTANCE: f32 = 3.2;
/// Camera height angle above the horizon, in degrees.
const CAMERA_ELEVATION_DEGREES: f32 = 20.0;
/// Camera orbit speed around the Y axis, in degrees per second.
const ORBIT_DEGREES_PER_SECOND: f32 = 10.0;
/// Direction from the surface towards the light (normalised in the shader).
const LIGHT_DIRECTION: [f32; 3] = [0.5, 0.8, 0.4];
/// Constant ambient light intensity.
const AMBIENT: f32 = 0.12;

/// Floats per vertex: position (3) + normal (3).
const FLOATS_PER_VERTEX: usize = 6;
/// Floats in the uniform block: view_proj (16) + model (16) + light_dir (4)
/// + base_color (4) + ambient (4). Mirrors `Uniforms` in `mesh.wgsl`; every member
///   is 16-byte aligned there, so the layout has no padding.
const UNIFORM_FLOATS: usize = 44;

/// Vertex/index buffers of the loaded mesh.
struct MeshGpu {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    base_color: [f32; 4],
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    depth_size: (u32, u32),
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// `None` when the shader is missing or invalid; the mesh is then not drawn.
    pipeline: Option<wgpu::RenderPipeline>,
    /// `None` when the mesh could not be loaded; nothing is drawn then.
    mesh: Option<MeshGpu>,
    start: Instant,
}

impl Renderer {
    /// Creates the GPU device, configures the window surface and loads the assets.
    /// Asset problems are logged to stderr and never fail construction.
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("failed to create surface: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no suitable GPU adapter: {e}"))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| format!("failed to create device: {e}"))?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface is not supported by the adapter")?;
        // Fifo (vsync) is always supported and is the spec default.
        config.present_mode = wgpu::PresentMode::Fifo;
        surface.configure(&device, &config);

        let depth_view = create_depth_view(&device, config.width, config.height);
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: (UNIFORM_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let assets_dir = assets::find_assets_dir();
        if assets_dir.is_none() {
            eprintln!("error: could not find an `assets` directory; nothing will be drawn");
        }
        let mesh = assets_dir
            .as_deref()
            .and_then(|dir| match load_mesh(&device, &queue, dir) {
                Ok(mesh) => Some(mesh),
                Err(err) => {
                    eprintln!("error: {err}");
                    None
                }
            });
        let pipeline = assets_dir.as_deref().and_then(|dir| {
            match build_pipeline(
                &device,
                &bind_group_layout,
                config.format,
                &shader_path(dir),
            ) {
                Ok(pipeline) => Some(pipeline),
                Err(err) => {
                    eprintln!("error: {err}");
                    None
                }
            }
        });

        Ok(Self {
            surface,
            device,
            queue,
            config,
            depth_view,
            depth_size: (size.width.max(1), size.height.max(1)),
            uniform_buffer,
            bind_group,
            pipeline,
            mesh,
            start: Instant::now(),
        })
    }

    /// Reconfigures the surface and depth buffer after a window resize.
    /// Zero sizes (minimized) are ignored.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.recreate_depth(width, height);
    }

    fn recreate_depth(&mut self, width: u32, height: u32) {
        self.depth_view = create_depth_view(&self.device, width, height);
        self.depth_size = (width, height);
    }

    /// Writes the camera, light and material uniforms for the current time.
    fn update_uniforms(&self, width: u32, height: u32, base_color: [f32; 4]) {
        let angle = (self.start.elapsed().as_secs_f32() * ORBIT_DEGREES_PER_SECOND).to_radians();
        let elevation = CAMERA_ELEVATION_DEGREES.to_radians();
        let eye = Vec3::new(
            CAMERA_DISTANCE * elevation.cos() * angle.cos(),
            CAMERA_DISTANCE * elevation.sin(),
            CAMERA_DISTANCE * elevation.cos() * angle.sin(),
        );
        let view = camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let aspect = width as f32 / height.max(1) as f32;
        let projection =
            camera::rh::proj::directx::perspective(FOV_Y_DEGREES.to_radians(), aspect, 0.1, 100.0);
        let view_proj = projection * view;
        let model = Mat4::IDENTITY;

        let mut data = [0.0_f32; UNIFORM_FLOATS];
        data[0..16].copy_from_slice(&view_proj.to_cols_array());
        data[16..32].copy_from_slice(&model.to_cols_array());
        data[32..35].copy_from_slice(&LIGHT_DIRECTION);
        data[36..40].copy_from_slice(&base_color);
        data[40] = AMBIENT;
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&data));
    }

    /// Renders one frame. Skips the frame when the surface is temporarily unavailable.
    pub fn render(&mut self) {
        use wgpu::CurrentSurfaceTexture as Cst;
        let (frame, reconfigure_after) = match self.surface.get_current_texture() {
            Cst::Success(frame) => (frame, false),
            // Usable this frame; the surface must be reconfigured only after the frame
            // is presented, because configuring destroys the acquired texture.
            Cst::Suboptimal(frame) => (frame, true),
            Cst::Outdated | Cst::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Cst::Timeout | Cst::Occluded | Cst::Validation => return,
        };
        // The depth attachment must match the colour attachment exactly; the frame can
        // briefly differ from the last `resize` event, so follow the frame's size.
        let frame_size = (frame.texture.width(), frame.texture.height());
        if frame_size != self.depth_size && frame_size.0 > 0 && frame_size.1 > 0 {
            self.recreate_depth(frame_size.0, frame_size.1);
        }
        if let Some(mesh) = &self.mesh {
            self.update_uniforms(frame_size.0, frame_size.1, mesh.base_color);
        }
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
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
                    view: &self.depth_view,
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
            if let (Some(pipeline), Some(mesh)) = (&self.pipeline, &self.mesh) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        if reconfigure_after {
            self.surface.configure(&self.device, &self.config);
        }
    }
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn shader_path(assets_dir: &Path) -> PathBuf {
    assets_dir.join("shaders").join("mesh.wgsl")
}

/// Loads `meshes/slice.gltf` and uploads it to GPU buffers.
fn load_mesh(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets_dir: &Path,
) -> Result<MeshGpu, String> {
    let MeshData {
        positions,
        normals,
        indices,
        base_color,
    } = assets::load_gltf(&assets_dir.join("meshes").join("slice.gltf"))?;

    let mut vertices = Vec::with_capacity(positions.len() * FLOATS_PER_VERTEX);
    for (position, normal) in positions.iter().zip(&normals) {
        vertices.extend_from_slice(position);
        vertices.extend_from_slice(normal);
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
    Ok(MeshGpu {
        vertex_buffer,
        index_buffer,
        index_count: indices.len() as u32,
        base_color,
    })
}

/// Reads the shader from disk and builds the render pipeline. Shader or pipeline
/// validation errors are captured in an error scope and returned, never panicked on.
fn build_pipeline(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    surface_format: wgpu::TextureFormat,
    shader_file: &Path,
) -> Result<wgpu::RenderPipeline, String> {
    let source = std::fs::read_to_string(shader_file)
        .map_err(|e| format!("cannot read shader {}: {e}", shader_file.display()))?;

    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("mesh shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("mesh pipeline layout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mesh pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: (FLOATS_PER_VERTEX * size_of::<f32>()) as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
            })],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(surface_format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    if let Some(err) = pollster::block_on(scope.pop()) {
        return Err(format!(
            "shader {} is invalid: {err}",
            shader_file.display()
        ));
    }
    Ok(pipeline)
}
