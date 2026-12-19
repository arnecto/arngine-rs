//! GPU plumbing shared by the renderers: the window surface, device, queue, window-sized
//! depth buffer, shadow-map creation and readable shader errors.

use std::path::Path;
use std::sync::Arc;

use winit::window::Window;

/// Background clear colour from the spec: dark grey (0.05, 0.05, 0.08).
pub const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.05,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Side length of the placeholder shadow map bound when shadows are disabled.
const DISABLED_SHADOW_MAP_SIZE: u32 = 1;

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    /// Depth attachment of the main pass, always the size of the current frame.
    pub depth_view: wgpu::TextureView,
    depth_size: (u32, u32),
}

/// An acquired surface texture; pass it back to `Gpu::present`.
pub struct Frame {
    pub texture: wgpu::SurfaceTexture,
    reconfigure_after: bool,
}

impl Gpu {
    /// Creates the device and configures the window surface.
    pub fn new(window: Arc<Window>, no_vsync: bool) -> Result<Self, String> {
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
        config.present_mode =
            choose_present_mode(no_vsync, &surface.get_capabilities(&adapter).present_modes);
        eprintln!("info: present mode {:?}", config.present_mode);
        surface.configure(&device, &config);
        let depth_view = create_depth_view(&device, config.width, config.height);
        Ok(Self {
            surface,
            device,
            queue,
            config,
            depth_view,
            depth_size: (size.width.max(1), size.height.max(1)),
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

    /// Acquires the next frame. `None` when the surface is temporarily unavailable.
    pub fn acquire(&mut self) -> Option<Frame> {
        use wgpu::CurrentSurfaceTexture as Cst;
        let (texture, reconfigure_after) = match self.surface.get_current_texture() {
            Cst::Success(frame) => (frame, false),
            // Usable this frame; the surface must be reconfigured only after the frame
            // is presented, because configuring destroys the acquired texture.
            Cst::Suboptimal(frame) => (frame, true),
            Cst::Outdated | Cst::Lost => {
                self.surface.configure(&self.device, &self.config);
                return None;
            }
            Cst::Timeout | Cst::Occluded | Cst::Validation => return None,
        };
        // The depth attachment must match the colour attachment exactly; the frame can
        // briefly differ from the last `resize` event, so follow the frame's size.
        let size = (texture.texture.width(), texture.texture.height());
        if size != self.depth_size && size.0 > 0 && size.1 > 0 {
            self.recreate_depth(size.0, size.1);
        }
        Some(Frame {
            texture,
            reconfigure_after,
        })
    }

    pub fn present(&self, frame: Frame) {
        self.queue.present(frame.texture);
        if frame.reconfigure_after {
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Creates the square shadow map: a render target for the shadow pass and a sampled
    /// depth texture for the main pass. `size` is ignored (a 1 x 1 placeholder is made)
    /// when shadows are disabled. Returns the view and the side length used.
    pub fn create_shadow_map(
        &self,
        shadows_enabled: bool,
        size: u32,
    ) -> Result<(wgpu::TextureView, u32), String> {
        let size = if shadows_enabled {
            size
        } else {
            DISABLED_SHADOW_MAP_SIZE
        };
        let max_size = self.device.limits().max_texture_dimension_2d;
        if size == 0 || size > max_size {
            return Err(format!(
                "shadow map size {size} is outside the supported range 1..={max_size}"
            ));
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow map"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok((view, size))
    }
}

/// Comparison sampler of the shadow map. Nearest filtering: each of the 3x3 taps is one
/// texel compare, so the nine taps carry equal weight. Clamp to edge keeps border taps
/// inside the map.
pub fn create_shadow_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("shadow sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    })
}

/// Closes the validation error scope opened around the creation of `module` and its
/// pipelines, turning a caught error into a one-line message.
pub fn check_shader(
    scope: wgpu::ErrorScopeGuard,
    module: &wgpu::ShaderModule,
    shader_file: &Path,
) -> Result<(), String> {
    let Some(err) = pollster::block_on(scope.pop()) else {
        return Ok(());
    };
    // The validation error only says "parsing error"; the details (message and
    // position) come from the module's compilation info.
    let info = pollster::block_on(module.get_compilation_info());
    let detail = info
        .messages
        .iter()
        .find(|m| m.message_type == wgpu::CompilationMessageType::Error)
        .map(|m| {
            // The first non-empty line is the summary; the rest is a source excerpt.
            let first = m
                .message
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or_default();
            match &m.location {
                Some(loc) => {
                    format!(
                        "line {}, column {}: {first}",
                        loc.line_number, loc.line_position
                    )
                }
                None => first.to_string(),
            }
        });
    let summary = match detail {
        Some(detail) => detail,
        None => err.to_string(),
    };
    // One line, so a broken file logs exactly one error line.
    let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
    Err(format!(
        "shader {} is invalid: {summary}",
        shader_file.display()
    ))
}

/// Picks the present mode: Fifo (vsync) by default; with `no_vsync`, Immediate if
/// supported, else Mailbox, else Fifo (always supported).
fn choose_present_mode(no_vsync: bool, supported: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    if no_vsync {
        for mode in [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox] {
            if supported.contains(&mode) {
                return mode;
            }
        }
    }
    wgpu::PresentMode::Fifo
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
