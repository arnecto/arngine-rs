//! The engine's scene renderer: camera, sun, two shadow maps, the ground and the props of a
//! world, soft shades on the ground and the sky, with the UI on top. What moves is drawn by
//! modules, each a `RenderLayer` that the renderer calls inside its passes. Screen effects go
//! over the picture of the scene, below the UI (`post`).
//!
//! Who owns what: the renderer has the device, the uniform block, the shadow maps, the
//! meshes of the props and the pipelines for them; a layer has its own buffers, bind groups
//! and pipelines, made with the renderer's `Gpu` and shader (`SceneRenderer::load_shader`).
//! Renderer and layers are held side by side by whoever runs them, like a world and its
//! system: a layer is brought up to date with what it shows before `SceneRenderer::render`.
//!
//! This is the module-author level of the engine: it shows `wgpu` types and makes no
//! promise to games, which will see none (`docs/PLAN_ENGINE_SPLIT.md`, step 8).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Mat4, Quat, Vec3, camera};
use winit::window::Window;

use crate::environment;
use crate::gpu::{self, CLEAR_COLOR, Frame, Gpu, RenderOptions};
use crate::screen_look::ScreenLook;
use crate::shader::ShaderSource;
use crate::shadow;
use crate::stats::DrawCount;
use crate::sun::Sun;
use crate::ui_layer::UiLayer;
use crate::world::{ObjectId, Prop};

pub(crate) mod mesh;
pub(crate) mod models;
pub(crate) mod particles;
mod pipeline;
pub(crate) mod post;
mod props;
mod shade;
pub(crate) mod skinning;

pub use pipeline::{LitPipeline, MESH_BUFFERS, SceneShader};
pub use shade::{GroundShade, GroundShades, MAX_GROUND_SHADES};

use pipeline::SceneLayouts;
use post::PostPass;
use props::PropMeshes;
use shade::SHADES_FLOATS;

/// File name of the scene shader in `assets/shaders/`. The shader of a module is joined
/// after it.
pub const SHADER_FILE: &str = "scene.wgsl";

/// The files of a shader in the order in which they are joined: the scene's and, after it, a
/// module's.
pub fn shader_files(assets_dir: &Path, module_file: Option<&str>) -> Vec<PathBuf> {
    joined_files(assets_dir, module_file.as_slice())
}

/// `shader_files` with any number of files after the scene's.
fn joined_files(assets_dir: &Path, module_files: &[&str]) -> Vec<PathBuf> {
    let dir = assets_dir.join("shaders");
    let names = std::iter::once(&SHADER_FILE).chain(module_files);
    names.map(|name| dir.join(name)).collect()
}

/// The vertical field of view of every camera that sets no other.
pub const FOV_Y_DEGREES: f32 = 60.0;
/// So near that the rifle in the hands of a player is whole, also at a wide view: what is
/// 0.14 m beside the eye leaves a picture of 96 degrees at 0.065 m, and a wider one nearer.
/// The depth is of 32 bits, so that this costs no fighting surfaces in a level: at 40 m it
/// tells 3 mm apart.
const NEAR_PLANE: f32 = 0.03;
const FAR_PLANE: f32 = 500.0;

/// Half width of the wide shadow map around the point the scene is about, across the light
/// (what is beyond it is lit).
const FAR_SHADOW_RADIUS: f32 = 40.0;
/// Half width of the sharp shadow map: a thing of up to 9 m. Its shadow lies along the
/// light, so it falls inside at any sun elevation.
const NEAR_SHADOW_RADIUS: f32 = 4.5;
/// Depth of both maps to each side of their centre, long enough for a low sun.
const SHADOW_DEPTH: f32 = 100.0;
/// Normal offset of the shadow lookup, in texels of the map.
const SHADOW_OFFSET_TEXELS: f32 = 2.5;
/// Depth bias of the lookups, in metres along the light.
const NEAR_BIAS: f32 = 0.006;
const FAR_BIAS: f32 = 0.03;

/// How the ground and the props answer the light, as `matte` in `scene.wgsl`: a faint broad
/// highlight and no mirroring.
const MATTE: [f32; 4] = [0.02, 12.0, 0.0, 0.0];

/// Where the shades on the ground begin in the uniform block.
const SHADES_START: usize = 84;
/// Where the light and sky of the level begin in the uniform block.
const ENVIRONMENT_START: usize = SHADES_START + SHADES_FLOATS;
/// Floats in the uniform block; mirrors `Uniforms` in `scene.wgsl`.
const UNIFORM_FLOATS: usize = ENVIRONMENT_START + environment::UNIFORM_FLOATS;

/// The two shadow maps, both around the point the scene is about: the sharp one, and the
/// wide one, which the shader reads only outside of the sharp one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowMap {
    Near,
    Far,
}

/// The parts of a frame in which a layer draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Depth only, into a shadow map. Not called when shadows are off.
    Shadow(ShadowMap),
    /// After the engine's own things and before the sky.
    Opaque,
    /// After everything opaque and the sky.
    Transparent,
}

/// What a module draws in the scene.
///
/// The engine has set bind group 0 (the uniform block) and, except in a shadow stage, group
/// 1 (the shadow maps); a layer must leave both as they are. Its own groups begin at 2. It
/// sets its pipelines and vertex buffers itself.
pub trait RenderLayer {
    /// Adds the shades that its things cast on the ground right below them.
    fn ground_shades(&self, _shades: &mut GroundShades) {}

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, counted: &mut DrawCount);
}

/// One thing of a pass. The order is what makes two runs give the same picture where
/// surfaces coincide, and what puts blended surfaces over all others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Props,
    Sky,
    /// The layer with this index.
    Layer(usize, Stage),
}

fn each_layer(layers: usize, stage: Stage) -> impl Iterator<Item = Item> {
    (0..layers).map(move |index| Item::Layer(index, stage))
}

/// The order of a shadow pass.
fn shadow_order(layers: usize, map: ShadowMap) -> impl Iterator<Item = Item> {
    std::iter::once(Item::Props).chain(each_layer(layers, Stage::Shadow(map)))
}

/// The order of the main pass: every layer's opaque things before any transparent ones.
fn main_order(layers: usize) -> impl Iterator<Item = Item> {
    std::iter::once(Item::Props)
        .chain(each_layer(layers, Stage::Opaque))
        .chain(std::iter::once(Item::Sky))
        .chain(each_layer(layers, Stage::Transparent))
}

/// What a frame shows, besides the layers.
pub struct SceneView<'a> {
    pub eye: Vec3,
    /// The point the camera looks at.
    pub target: Vec3,
    /// How far the camera leans to its right about what it looks along, in radians.
    pub roll: f32,
    /// How much is seen from the bottom to the top of the picture, in radians.
    pub fov_y: f32,
    /// The point the scene is about: the shadow maps are centred on it, the wide one at
    /// height 0.
    pub focus: Vec3,
    /// The ground and the props (`World::props`).
    pub props: &'a [Prop],
    /// The props to show as selected.
    pub highlight: &'a [ObjectId],
    /// The screen effects.
    pub look: &'a ScreenLook,
    /// The time of the simulation in seconds, for the screen effects that move.
    pub time: f32,
}

impl SceneView<'_> {
    /// What is up for the camera; not at right angles to where it looks.
    fn up(&self) -> Vec3 {
        // Exactly up for all that do not lean.
        if self.roll == 0.0 {
            return Vec3::Y;
        }
        let ahead = (self.target - self.eye).normalize_or(Vec3::X);
        Quat::from_axis_angle(ahead, self.roll) * Vec3::Y
    }
}

/// What a frame took, in CPU time, and drew (in all passes, without the UI).
#[derive(Clone, Copy, Debug)]
pub struct FrameCost {
    /// Waiting for the surface (`Gpu::acquire`).
    pub acquire: Duration,
    /// The engine's own uploads.
    pub uploads: Duration,
    pub encode: Duration,
    pub submit: Duration,
    pub present: Duration,
    pub drawn: DrawCount,
}

/// The pipelines of the engine's own things. Built apart from their use
/// (`SceneRenderer::use_pipelines`), so that on a reload they change together with those of
/// the modules, or not at all.
pub struct ScenePipelines {
    props: wgpu::RenderPipeline,
    near_shadow: wgpu::RenderPipeline,
    far_shadow: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
}

pub struct SceneRenderer {
    gpu: Gpu,
    /// The sun that lights and shadows the scene.
    pub sun: Sun,
    layouts: SceneLayouts,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    near_shadow_view: wgpu::TextureView,
    far_shadow_view: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    shadows_enabled: bool,
    shadow_size: u32,
    /// `None` when a shader is missing or invalid; nothing of the scene is drawn then.
    pipelines: Option<ScenePipelines>,
    props: PropMeshes,
    post: PostPass,
    /// `None` when no `assets` directory was found; there is no shader then.
    assets_dir: Option<PathBuf>,
}

impl SceneRenderer {
    /// Creates the GPU device and what the engine draws with, except the pipelines
    /// (`build_pipelines`).
    pub fn new(
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        let gpu = Gpu::new(window, options.no_vsync)?;
        let device = &gpu.device;
        let shadows_enabled = !options.no_shadows;
        let (near_shadow_view, shadow_size) =
            gpu.create_shadow_map(shadows_enabled, options.shadow_size)?;
        let (far_shadow_view, _) = gpu.create_shadow_map(shadows_enabled, options.shadow_size)?;
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene uniforms"),
            size: (UNIFORM_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let depth_texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layouts = SceneLayouts {
            uniforms: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene uniform layout"),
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
            }),
            shadow_maps: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("shadow map layout"),
                entries: &[
                    depth_texture(0),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    depth_texture(2),
                ],
            }),
        };
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene uniform bind group"),
            layout: &layouts.uniforms,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        // Linear filtering: each tap blends the comparisons of four texels, which keeps
        // shadow edges free of stair steps.
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow map bind group"),
            layout: &layouts.shadow_maps,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&near_shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&far_shadow_view),
                },
            ],
        });
        let props = PropMeshes::new(&gpu);
        let post = PostPass::new(&gpu.device);
        Ok(Self {
            gpu,
            sun: Sun::default(),
            layouts,
            uniform_buffer,
            uniform_bind_group,
            near_shadow_view,
            far_shadow_view,
            shadow_bind_group,
            shadows_enabled,
            shadow_size,
            pipelines: None,
            props,
            post,
            assets_dir,
        })
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn gpu_mut(&mut self) -> &mut Gpu {
        &mut self.gpu
    }

    /// Whether there is what it takes to draw the scene.
    pub fn ready(&self) -> bool {
        self.pipelines.is_some()
    }

    /// Makes the meshes of props of these sizes now, not in the frame that first shows one.
    /// Props are drawn by size in this order.
    pub fn prepare_props(&mut self, sizes: impl IntoIterator<Item = Vec3>) {
        for half_extents in sizes {
            self.props.prepare(&self.gpu, half_extents);
        }
    }

    /// Reads the scene shader, with the module's file `module_file` (in `assets/shaders/`)
    /// joined after it if there is one, and lets `build` make pipelines of it. An error in
    /// a file or in a pipeline is returned, in one line that names the file and the place.
    pub fn load_shader<T>(
        &self,
        module_file: Option<&str>,
        build: impl FnOnce(&SceneShader<'_>) -> T,
    ) -> Result<T, String> {
        self.load_joined(module_file.as_slice(), build)
    }

    /// `load_shader` with any number of files after the scene's.
    fn load_joined<T>(
        &self,
        module_files: &[&str],
        build: impl FnOnce(&SceneShader<'_>) -> T,
    ) -> Result<T, String> {
        let assets_dir = self
            .assets_dir
            .as_deref()
            .ok_or("no `assets` directory; cannot load a shader")?;
        let source = ShaderSource::read(&joined_files(assets_dir, module_files))?;
        let device = &self.gpu.device;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = SceneShader {
            device,
            module: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(module_files.last().unwrap_or(&SHADER_FILE)),
                source: wgpu::ShaderSource::Wgsl(source.text().into()),
            }),
            layouts: &self.layouts,
            format: self.gpu.config.format,
            shadows_enabled: self.shadows_enabled,
        };
        let built = build(&shader);
        gpu::check_shader(scope, &shader.module, &source)?;
        Ok(built)
    }

    /// Builds the engine's pipelines from the scene shader alone, so that an error in it is
    /// not taken for one of a module. `use_pipelines` puts them to use.
    pub fn build_pipelines(&self) -> Result<ScenePipelines, String> {
        self.load_shader(None, |shader| {
            let layout = shader.layout("scene pipeline layout", &[]);
            let back = Some(wgpu::Face::Back);
            ScenePipelines {
                props: shader.lit(&LitPipeline {
                    label: "prop pipeline",
                    layout: &layout,
                    entry_points: ("vs_main", "fs_main"),
                    buffers: &MESH_BUFFERS,
                    cull: back,
                    blended: false,
                }),
                near_shadow: shader.shadow("prop shadow pipeline", ShadowMap::Near, back),
                far_shadow: shader.shadow("prop far shadow pipeline", ShadowMap::Far, back),
                sky: shader.sky(&layout),
            }
        })
    }

    pub fn use_pipelines(&mut self, pipelines: ScenePipelines) {
        self.pipelines = Some(pipelines);
    }

    /// Reads the shader of the screen effects. It is not one of the scene's: with an error in it
    /// the scene is drawn all the same, with the effects as they were before or without.
    pub(crate) fn load_screen_effects(&mut self) -> Result<(), String> {
        match &self.assets_dir {
            Some(assets_dir) => self.post.load_shader(&self.gpu, assets_dir),
            None => Ok(()),
        }
    }

    fn write_uniforms(&self, view: &SceneView<'_>, shades: &GroundShades, size: (u32, u32)) {
        let look = camera::rh::view::look_at_mat4(view.eye, view.target, view.up());
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let projection =
            camera::rh::proj::directx::perspective(view.fov_y, aspect, NEAR_PLANE, FAR_PLANE);
        let light = self.sun.direction();
        let [near, far] = [ShadowMap::Near, ShadowMap::Far]
            .map(|map| shadow_view_proj(map, light, view.focus, self.shadow_size));
        let offset = |radius: f32| SHADOW_OFFSET_TEXELS * 2.0 * radius / self.shadow_size as f32;
        let bias = |metres: f32| metres / (2.0 * SHADOW_DEPTH);

        let mut data = [0.0_f32; UNIFORM_FLOATS];
        let view_proj = projection * look;
        data[0..16].copy_from_slice(&view_proj.to_cols_array());
        data[16..32].copy_from_slice(&view_proj.inverse().to_cols_array());
        data[32..48].copy_from_slice(&near.to_cols_array());
        data[48..64].copy_from_slice(&far.to_cols_array());
        data[64..67].copy_from_slice(&light.to_array());
        data[68..72].copy_from_slice(&[
            offset(NEAR_SHADOW_RADIUS),
            bias(NEAR_BIAS),
            offset(FAR_SHADOW_RADIUS),
            bias(FAR_BIAS),
        ]);
        data[72..75].copy_from_slice(&view.eye.to_array());
        data[76..80].copy_from_slice(&MATTE);
        // All of the sky light where nothing shades.
        data[80] = 1.0;
        data[SHADES_START..ENVIRONMENT_START].copy_from_slice(shades.data());
        data[ENVIRONMENT_START..].copy_from_slice(&self.sun.environment.uniforms());
        self.gpu
            .queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&data));
    }

    /// Draws `view` and the layers, in their order, into `frame` (`Gpu::acquire`), with the
    /// screen effects and the UI on top, and presents it. The layers must be up to date by then.
    pub fn render(
        &mut self,
        frame: Frame,
        view: &SceneView<'_>,
        layers: &[&dyn RenderLayer],
        ui: Option<&mut UiLayer>,
    ) -> FrameCost {
        let start = Instant::now();
        let acquire = frame.waited;
        let texture = &frame.texture.texture;
        let size = (texture.width(), texture.height());
        let mut shades = GroundShades::default();
        for layer in layers {
            layer.ground_shades(&mut shades);
        }
        self.write_uniforms(view, &shades, size);
        self.props.update(&self.gpu, view.props, view.highlight);
        let uploads = start.elapsed();

        let start = Instant::now();
        let mut drawn = DrawCount::default();
        let surface = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let before_effects = self.post.prepare(&self.gpu, view, size);
        let effects = before_effects.is_some();
        let target = before_effects.unwrap_or(&surface);
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if self.shadows_enabled
            && let Some(pipelines) = &self.pipelines
        {
            for (map, view, pipeline) in [
                (
                    ShadowMap::Near,
                    &self.near_shadow_view,
                    &pipelines.near_shadow,
                ),
                (ShadowMap::Far, &self.far_shadow_view, &pipelines.far_shadow),
            ] {
                let mut pass = shadow_pass(&mut encoder, view);
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                for item in shadow_order(layers.len(), map) {
                    match item {
                        Item::Props => {
                            pass.set_pipeline(pipeline);
                            self.props.draw(&mut pass, &mut drawn, false);
                        }
                        Item::Layer(index, stage) => {
                            layers[index].draw(stage, &mut pass, &mut drawn);
                        }
                        Item::Sky => {}
                    }
                }
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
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
            if let Some(pipelines) = &self.pipelines {
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                pass.set_bind_group(1, &self.shadow_bind_group, &[]);
                for item in main_order(layers.len()) {
                    match item {
                        Item::Props => {
                            pass.set_pipeline(&pipelines.props);
                            self.props.draw(&mut pass, &mut drawn, true);
                        }
                        // Where nothing opaque was drawn.
                        Item::Sky => {
                            pass.set_pipeline(&pipelines.sky);
                            pass.draw(0..3, 0..1);
                            drawn.draw(1, 1);
                        }
                        Item::Layer(index, stage) => {
                            layers[index].draw(stage, &mut pass, &mut drawn);
                        }
                    }
                }
            }
        }
        if effects {
            self.post.draw(&mut encoder, &surface);
            drawn.draw(1, 1);
        }
        let buffers = ui.map_or_else(Vec::new, |ui| {
            ui.paint(&self.gpu, &mut encoder, &surface, size)
        });
        let commands = encoder.finish();
        let encode = start.elapsed();
        let start = Instant::now();
        self.gpu.queue.submit(buffers.into_iter().chain([commands]));
        let submit = start.elapsed();
        let start = Instant::now();
        self.gpu.count_drawn(drawn);
        self.gpu.present(frame);
        FrameCost {
            acquire,
            uploads,
            encode,
            submit,
            present: start.elapsed(),
            drawn,
        }
    }
}

/// Whether a thing at `position` that reaches `reach` metres to each side can touch the near
/// shadow map around `focus`. Inside that map the shader reads no other, so what is there has
/// to be drawn into it.
pub fn in_near_shadow_map(position: Vec3, focus: Vec3, reach: f32) -> bool {
    // The corners of the map are at its half width times the square root of 2.
    position.distance(focus) <= NEAR_SHADOW_RADIUS * std::f32::consts::SQRT_2 + reach
}

/// Whether a thing at `position` lies in the far shadow map around `focus`; one beyond has
/// nothing to shade there.
pub fn in_far_shadow_map(position: Vec3, focus: Vec3) -> bool {
    position.distance(focus) <= FAR_SHADOW_RADIUS
}

/// The projection of a shadow map for a sun towards `light`.
fn shadow_view_proj(map: ShadowMap, light: Vec3, focus: Vec3, shadow_size: u32) -> Mat4 {
    let (centre, radius) = match map {
        ShadowMap::Near => (focus, NEAR_SHADOW_RADIUS),
        ShadowMap::Far => (Vec3::new(focus.x, 0.0, focus.z), FAR_SHADOW_RADIUS),
    };
    texel_snapped(
        shadow::light_view_proj_box(light, centre, radius, SHADOW_DEPTH),
        shadow_size,
    )
}

/// Shifts a light projection by less than a texel so that the world origin lands on a
/// whole texel; shadow edges then do not crawl while the covered area moves.
fn texel_snapped(light_view_proj: Mat4, size: u32) -> Mat4 {
    let texel = 2.0 / size.max(1) as f32;
    let origin = light_view_proj.w_axis.truncate().truncate();
    let shift = (origin / texel).round() * texel - origin;
    Mat4::from_translation(shift.extend(0.0)) * light_view_proj
}

/// A depth-only pass into a shadow map, cleared first.
fn shadow_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("scene shadow"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a layer, with one, with two: the engine's own things first, then the layers
    /// in their order, the sky behind what is opaque, and all that is transparent last.
    #[test]
    fn layers_draw_in_their_order_around_the_sky() {
        use Item::{Layer, Props, Sky};
        use Stage::{Opaque, Shadow, Transparent};
        let main = |layers| main_order(layers).collect::<Vec<_>>();
        assert_eq!(main(0), [Props, Sky]);
        assert_eq!(
            main(1),
            [Props, Layer(0, Opaque), Sky, Layer(0, Transparent)]
        );
        assert_eq!(
            main(2),
            [
                Props,
                Layer(0, Opaque),
                Layer(1, Opaque),
                Sky,
                Layer(0, Transparent),
                Layer(1, Transparent)
            ]
        );
        for map in [ShadowMap::Near, ShadowMap::Far] {
            let order: Vec<_> = shadow_order(2, map).collect();
            assert_eq!(order, [Props, Layer(0, Shadow(map)), Layer(1, Shadow(map))]);
        }
    }

    #[test]
    fn the_scene_shader_stands_alone_and_reads_the_uniform_block_as_it_is_written() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let source = ShaderSource::read(&shader_files(&assets, None)).expect("it is there");
        let shader = source.check().unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(
            shader.struct_size("Uniforms"),
            Some(UNIFORM_FLOATS * size_of::<f32>())
        );
        for entry_point in [
            "vs_main",
            "fs_main",
            "vs_shadow",
            "vs_shadow_far",
            "vs_sky",
            "fs_sky",
        ] {
            assert!(shader.has_entry_point(entry_point), "{entry_point}");
        }
        let room = format!("const MAX_GROUND_SHADES: u32 = {MAX_GROUND_SHADES}u;");
        assert!(source.text().contains(&room));
    }

    #[test]
    fn the_shadow_maps_cover_a_thing_and_its_shadow_for_every_sun() {
        // About 4.6 m long, standing on the ground.
        let half = Vec3::new(2.3, 0.7, 1.1);
        let thing = Vec3::new(37.3, 0.845, -12.7);
        let ground = Vec3::new(thing.x, 0.0, thing.z);
        let inside = |p: Vec3| p.x.abs() <= 0.99 && p.y.abs() <= 0.99 && (0.0..=1.0).contains(&p.z);
        let mut sun = Sun::default();
        for step in 0..=85 {
            let elevation = 5.0 + step as f32;
            for azimuth in [0.0, 38.7, 90.0, 215.0, 360.0] {
                sun.set_angles(azimuth, elevation);
                let light = sun.direction();
                let near = shadow_view_proj(ShadowMap::Near, light, thing, 2048);
                let far = shadow_view_proj(ShadowMap::Far, light, thing, 2048);
                assert!(near.is_finite() && far.is_finite(), "{azimuth} {elevation}");
                for i in 0..8 {
                    let sign = |bit: i32| if i & bit == 0 { -1.0 } else { 1.0 };
                    let corner = thing + half * Vec3::new(sign(1), sign(2), sign(4));
                    let shadow = corner - light * (corner.y / light.y);
                    for point in [corner, shadow] {
                        let ndc = near.project_point3(point);
                        assert!(inside(ndc), "{azimuth} {elevation} {point}: {ndc}");
                    }
                }
                for offset in [Vec3::new(3.0, 2.0, 3.0), Vec3::new(-20.0, 0.0, 20.0)] {
                    let ndc = far.project_point3(ground + offset);
                    assert!(inside(ndc), "{azimuth} {elevation} {offset}: {ndc}");
                }
                // The world's origin lands on a whole texel, so edges do not crawl.
                for matrix in [near, far] {
                    let origin = matrix.project_point3(Vec3::ZERO) * 1024.0;
                    let off = (origin - origin.round()).truncate().abs();
                    assert!(off.max_element() < 2e-2, "{origin}");
                }
            }
        }
    }

    #[test]
    fn things_near_the_focus_are_drawn_into_the_near_map_and_far_ones_into_none() {
        let focus = Vec3::new(10.0, 1.0, 0.0);
        let at = |offset: f32| focus + Vec3::Z * offset;
        for offset in [0.0, 2.0, 4.5, 8.0] {
            assert!(in_near_shadow_map(at(offset), focus, 2.5), "{offset}");
        }
        assert!(!in_near_shadow_map(at(10.0), focus, 2.5));
        assert!(!in_near_shadow_map(at(8.0), focus, 0.5));
        assert!(in_far_shadow_map(at(FAR_SHADOW_RADIUS), focus));
        assert!(!in_far_shadow_map(at(FAR_SHADOW_RADIUS + 0.5), focus));
        // Everything that the near map can hold is in the far one's reach.
        assert!(in_far_shadow_map(at(8.9), focus));
    }
}
