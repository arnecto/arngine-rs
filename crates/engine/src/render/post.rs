//! The screen effects (`ScreenLook`): one pass over the finished scene, before the UI.
//!
//! While an effect is on, the scene is drawn into a texture of the size and format of the
//! surface, and this pass brings it from there to the surface. While all are off, the scene goes
//! to the surface as if there were no such pass, and the texture is not even made.
//!
//! The smear is made of how fast the camera turns, not of the pictures before: that needs no
//! more memory, no more passes and is the same at every frame rate. The price is that things
//! which turn with the camera, such as the arms of a player, smear with the rest.

use std::path::Path;

use glam::{Mat3, Quat, Vec3};

use super::SceneView;
use crate::gpu::{self, Gpu};
use crate::screen_look::{ScreenEffect, ScreenLook};
use crate::shader::ShaderSource;

/// Its file in `assets/shaders/`.
pub(crate) const SHADER_FILE: &str = "post.wgsl";
/// Floats in the uniform block; mirrors `Look` in `post.wgsl`.
const UNIFORM_FLOATS: usize = 16;
/// Another pattern of the grain so many times a second, and so many patterns.
const GRAIN_RATE: f32 = 30.0;
const GRAIN_PATTERNS: f32 = 4096.0;
/// How long a picture is exposed with a smear of 1, in seconds.
const SHUTTER: f32 = 1.0 / 30.0;
/// The most that a smear covers, in radians.
const MAX_SMEAR: f32 = 0.2;
/// A camera that turns faster than this (radians a second) has jumped.
const JUMP_RATE: f32 = 50.0;

/// How fast the camera turns, by the time of the simulation.
#[derive(Default)]
struct Turning {
    last: Option<(Quat, f32)>,
    rate: Vec3,
}

impl Turning {
    /// Notes how the camera is turned at `time`. It gives the turn in radians a second about the
    /// camera's own right, up and back.
    fn follow(&mut self, camera: Quat, time: f32) -> Vec3 {
        let Some((before, at)) = self.last else {
            self.last = Some((camera, time));
            return Vec3::ZERO;
        };
        // More frames than steps, or a pause: it turns as fast as it did.
        if time == at {
            return self.rate;
        }
        self.last = Some((camera, time));
        let mut turn = before.inverse() * camera;
        if turn.w < 0.0 {
            turn = -turn;
        }
        let rate = turn.to_scaled_axis() / (time - at);
        let jumped = time < at || !rate.is_finite() || rate.length() > JUMP_RATE;
        self.rate = if jumped { Vec3::ZERO } else { rate };
        self.rate
    }
}

/// How the camera is turned: its right, up and back as x, y and z.
fn turned(view: &SceneView<'_>) -> Quat {
    let ahead = (view.target - view.eye).normalize_or(Vec3::NEG_Z);
    let right = ahead.cross(view.up()).normalize_or(Vec3::X);
    Quat::from_mat3(&Mat3::from_cols(right, right.cross(ahead), -ahead))
}

fn uniforms(look: &ScreenLook, view: &SceneView<'_>, aspect: f32, rate: Vec3) -> [f32; 16] {
    let of = |effect| look.strength(effect);
    let smear = of(ScreenEffect::Smear);
    let turn = (rate * SHUTTER * smear).clamp_length_max(MAX_SMEAR);
    [
        aspect,
        (view.fov_y * 0.5).tan(),
        (view.time * GRAIN_RATE).floor().rem_euclid(GRAIN_PATTERNS),
        0.0,
        of(ScreenEffect::WideLens),
        of(ScreenEffect::Vignette),
        of(ScreenEffect::Grain),
        of(ScreenEffect::Fringe),
        of(ScreenEffect::Exposure).exp2(),
        1.0 + 0.75 * of(ScreenEffect::Contrast),
        of(ScreenEffect::Desaturate),
        // A camera that stands still costs no samples.
        turn.length(),
        turn.x,
        turn.y,
        turn.z,
        0.0,
    ]
}

/// The picture of the scene, on its way to the surface.
struct Picture {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

pub(super) struct PostPass {
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// `None` until the shader was good once; there are no screen effects then.
    pipeline: Option<wgpu::RenderPipeline>,
    /// Made when an effect is first on, and again for another size.
    picture: Option<Picture>,
    turning: Turning,
}

impl PostPass {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen effects layout"),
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
        Self {
            layout,
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("screen effects uniforms"),
                size: (UNIFORM_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            // Clamps to the edge, which fringes and smears may reach over.
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("screen effects sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipeline: None,
            picture: None,
            turning: Turning::default(),
        }
    }

    /// Reads the shader and uses it from now on. On an error the one from before stays.
    pub(super) fn load_shader(&mut self, gpu: &Gpu, assets_dir: &Path) -> Result<(), String> {
        let source = ShaderSource::read(&[assets_dir.join("shaders").join(SHADER_FILE)])?;
        let device = &gpu.device;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(SHADER_FILE),
            source: wgpu::ShaderSource::Wgsl(source.text().into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("screen effects pipeline layout"),
            bind_group_layouts: &[Some(&self.layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("screen effects pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_post"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_post"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(gpu.config.format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        gpu::check_shader(scope, &module, &source)?;
        self.pipeline = Some(pipeline);
        Ok(())
    }

    /// Makes ready for `view` in a picture of `size` pixels. Where the scene is to be drawn to
    /// for `draw`; `None` if no effect is on or can be drawn, and the scene goes to the surface.
    pub(super) fn prepare(
        &mut self,
        gpu: &Gpu,
        view: &SceneView<'_>,
        size: (u32, u32),
    ) -> Option<&wgpu::TextureView> {
        if view.look.is_plain() || self.pipeline.is_none() {
            // So that the smear does not begin with a turn of long ago.
            self.turning = Turning::default();
            return None;
        }
        let rate = self.turning.follow(turned(view), view.time);
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let data = uniforms(view.look, view, aspect, rate);
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&data));
        let format = gpu.config.format;
        self.picture
            .take_if(|picture| (picture.size, picture.format) != (size, format));
        if self.picture.is_none() {
            self.picture = Some(self.new_picture(&gpu.device, size, format));
        }
        self.picture.as_ref().map(|picture| &picture.view)
    }

    fn new_picture(
        &self,
        device: &wgpu::Device,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> Picture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture before the screen effects"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("screen effects bind group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Picture {
            size,
            format,
            view,
            bind_group,
        }
    }

    /// Draws the picture that `prepare` gave onto `surface`.
    pub(super) fn draw(&self, encoder: &mut wgpu::CommandEncoder, surface: &wgpu::TextureView) {
        let (Some(pipeline), Some(picture)) = (&self.pipeline, &self.picture) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("screen effects"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: surface,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &picture.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_stands_alone_and_reads_the_uniform_block_as_it_is_written() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let file = assets.join("shaders").join(SHADER_FILE);
        let source = ShaderSource::read(&[file]).expect("it is there");
        let shader = source.check().unwrap_or_else(|err| panic!("{err}"));
        let size = UNIFORM_FLOATS * size_of::<f32>();
        assert_eq!(shader.struct_size("Look"), Some(size));
        for entry_point in ["vs_post", "fs_post"] {
            assert!(shader.has_entry_point(entry_point), "{entry_point}");
        }
    }

    fn view(look: &ScreenLook, target: Vec3, roll: f32, time: f32) -> SceneView<'_> {
        SceneView {
            eye: Vec3::ZERO,
            target,
            roll,
            fov_y: 1.0,
            focus: Vec3::ZERO,
            props: &[],
            highlight: &[],
            look,
            time,
        }
    }

    #[test]
    fn the_smear_is_that_of_the_turn_however_the_frames_fall() {
        let look = ScreenLook::default();
        let at = |yaw: f32| Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let step = 1.0 / 60.0;
        for steps_a_frame in [1, 2, 5] {
            let mut turning = Turning::default();
            for frame in 0..4 {
                let time = (frame * steps_a_frame) as f32 * step;
                // To the left at 2 radians a second, about its own up.
                let camera = turned(&view(&look, at(2.0 * time), 0.0, time));
                let rate = turning.follow(camera, time);
                if frame > 0 {
                    assert!(rate.distance(Vec3::Y * 2.0) < 0.02, "{rate}");
                    // A frame without a step between is the same.
                    assert_eq!(turning.follow(camera, time), rate);
                }
            }
        }
        // To the right about what it looks along is against the back.
        let mut turning = Turning::default();
        turning.follow(turned(&view(&look, Vec3::X, 0.0, 0.0)), 0.0);
        let rate = turning.follow(turned(&view(&look, Vec3::X, 0.1, 0.5)), 0.5);
        assert!(rate.distance(Vec3::Z * -0.2) < 1e-3, "{rate}");
    }

    #[test]
    fn a_jump_and_a_new_beginning_do_not_smear() {
        let look = ScreenLook::default();
        let mut turning = Turning::default();
        let ahead = turned(&view(&look, Vec3::X, 0.0, 0.0));
        let back = turned(&view(&look, -Vec3::X, 0.0, 0.0));
        assert_eq!(turning.follow(ahead, 1.0), Vec3::ZERO);
        assert_eq!(turning.follow(back, 1.02), Vec3::ZERO);
        assert_eq!(turning.follow(ahead, 0.0), Vec3::ZERO);
        // Straight up there is no right by itself.
        assert!(turned(&view(&look, Vec3::Y, 0.0, 0.0)).is_finite());
    }

    #[test]
    fn effects_that_are_off_leave_the_colours_alone() {
        let mut look = ScreenLook::default();
        let data = uniforms(&look, &view(&look, Vec3::X, 0.0, 0.0), 1.5, Vec3::Y);
        assert_eq!(data[4..], [0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 0., 0.]);
        look.set(ScreenEffect::Exposure, 1.0).expect("a strength");
        look.set(ScreenEffect::Smear, 1.0).expect("a strength");
        let fast = Vec3::Y * 40.0;
        let data = uniforms(&look, &view(&look, Vec3::X, 0.0, 0.0), 1.5, fast);
        assert_eq!(data[8], 2.0);
        assert!((data[13] - MAX_SMEAR).abs() < 1e-6);
    }
}
