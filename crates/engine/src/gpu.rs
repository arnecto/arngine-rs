//! GPU plumbing shared by the renderers: the window surface, device, queue, window-sized
//! depth buffer, shadow-map creation, readable shader errors, the renderer settings and
//! the read-back of a frame for `--screenshot`.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use winit::window::Window;

use crate::log;
use crate::shader::ShaderSource;
use crate::shadow::DEFAULT_SHADOW_MAP_SIZE;
use crate::stats::DrawCount;
use crate::stats_overlay::{self, StatsOverlay};

/// Background clear colour from the spec: dark grey (0.05, 0.05, 0.08).
pub const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.05,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Set to anything, it makes every program bend skinned models as on an adapter without
/// storage buffers in the vertex shader (`Gpu::vertex_storage`), to test that way elsewhere.
const NO_VERTEX_STORAGE: &str = "ARNGINE_NO_VERTEX_STORAGE";

/// Side length of the placeholder shadow map bound when shadows are disabled.
const DISABLED_SHADOW_MAP_SIZE: u32 = 1;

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

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    /// Depth attachment of the main pass, always the size of the current frame.
    pub depth_view: wgpu::TextureView,
    depth_size: (u32, u32),
    /// What the adapter lets the surface be used for.
    surface_usages: wgpu::TextureUsages,
    vertex_storage: bool,
    /// Frames presented so far.
    presented: u64,
    /// The next presented frame is to be read back (`request_capture`).
    capture_requested: bool,
    captured: Option<Result<Picture, CaptureError>>,
    adapter: wgpu::AdapterInfo,
    /// What F3 shows; painted by `present`.
    overlay: StatsOverlay,
}

/// A frame read back from the GPU: three bytes a pixel (red, green, blue, as stored in
/// the surface), rows from the top.
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Why `--screenshot` could not produce its file.
#[derive(Debug)]
pub(crate) enum CaptureError {
    /// The adapter cannot copy from the window surface.
    CopyUnsupported,
    /// The surface has a format that is not 8-bit RGBA or BGRA.
    Format(wgpu::TextureFormat),
    Poll(wgpu::PollError),
    Map(wgpu::BufferAsyncError),
    Range(wgpu::MapRangeError),
    /// The map callback was dropped without being called.
    NoAnswer,
    /// The renderer has no shader or mesh to draw with.
    NothingToDraw,
    /// No frame could be drawn for this long.
    Stalled(std::time::Duration),
    /// The window was closed before the picture was taken.
    Closed,
    /// The picture does not fit a BMP file.
    Encode,
    Write(PathBuf, std::io::Error),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("screenshot: ")?;
        match self {
            Self::CopyUnsupported => {
                f.write_str("this graphics adapter cannot copy from the window surface")
            }
            Self::Format(format) => write!(f, "unsupported surface format {format:?}"),
            Self::Poll(err) => write!(f, "waiting for the GPU failed: {err}"),
            Self::Map(err) => write!(f, "cannot map the copied picture: {err}"),
            Self::Range(err) => write!(f, "cannot read the copied picture: {err}"),
            Self::NoAnswer => f.write_str("the GPU did not report the copy"),
            Self::NothingToDraw => f.write_str("the shader or the mesh could not be loaded"),
            Self::Stalled(time) => write!(f, "no frame was drawn for {} s", time.as_secs()),
            Self::Closed => f.write_str("the window was closed before the picture was taken"),
            Self::Encode => f.write_str("the picture does not fit a BMP file"),
            Self::Write(path, err) => write!(f, "cannot write {}: {err}", path.display()),
        }
    }
}

impl std::error::Error for CaptureError {}

/// An acquired surface texture; pass it back to `Gpu::present`.
pub struct Frame {
    pub texture: wgpu::SurfaceTexture,
    /// How long `acquire` took.
    pub(crate) waited: Duration,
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
        let info = adapter.get_info();
        log::info(
            "renderer",
            format_args!(
                "adapter {}, backend {}",
                info.name,
                stats_overlay::backend_name(info.backend)
            ),
        );
        let flags = adapter.get_downlevel_capabilities().flags;
        let mut vertex_storage = flags.contains(wgpu::DownlevelFlags::VERTEX_STORAGE);
        let found = if vertex_storage { "yes" } else { "no" };
        let switched_off = std::env::var_os(NO_VERTEX_STORAGE).is_some();
        vertex_storage &= !switched_off;
        log::info(
            "renderer",
            format_args!(
                "storage buffers in the vertex shader: {found}{}",
                if switched_off {
                    ", not used (ARNGINE_NO_VERTEX_STORAGE)"
                } else {
                    ""
                }
            ),
        );
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| format!("failed to create device: {e}"))?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface is not supported by the adapter")?;
        let capabilities = surface.get_capabilities(&adapter);
        config.present_mode = choose_present_mode(no_vsync, &capabilities.present_modes);
        log::info(
            "renderer",
            format_args!(
                "present mode {:?}, {} x {} pixels",
                config.present_mode, config.width, config.height
            ),
        );
        surface.configure(&device, &config);
        let depth_view = create_depth_view(&device, config.width, config.height);
        Ok(Self {
            surface,
            device,
            queue,
            config,
            depth_view,
            depth_size: (size.width.max(1), size.height.max(1)),
            surface_usages: capabilities.usages,
            vertex_storage,
            presented: 0,
            capture_requested: false,
            captured: None,
            adapter: info,
            overlay: StatsOverlay::default(),
        })
    }

    /// Whether a vertex shader may read storage buffers. Old adapters and drivers have them
    /// in other shaders only.
    pub(crate) fn vertex_storage(&self) -> bool {
        self.vertex_storage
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
        let start = Instant::now();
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
            waited: start.elapsed(),
            reconfigure_after,
        })
    }

    /// Lets presented frames be read back. Only for `--screenshot`: other runs keep the
    /// surface as it is.
    pub(crate) fn enable_capture(&mut self) -> Result<(), CaptureError> {
        if !self.surface_usages.contains(wgpu::TextureUsages::COPY_SRC) {
            return Err(CaptureError::CopyUnsupported);
        }
        is_bgra(self.config.format)?;
        self.config.usage |= wgpu::TextureUsages::COPY_SRC;
        self.surface.configure(&self.device, &self.config);
        Ok(())
    }

    /// Reads back the next presented frame; needs `enable_capture`.
    pub(crate) fn request_capture(&mut self) {
        self.capture_requested = true;
    }

    /// The frame read back since the last call.
    pub(crate) fn take_capture(&mut self) -> Option<Result<Picture, CaptureError>> {
        self.captured.take()
    }

    /// Frames presented so far.
    pub(crate) fn presented(&self) -> u64 {
        self.presented
    }

    /// Tells the statistics overlay what the frame about to be presented draws (without
    /// UI). A renderer that does not call this shows no counts.
    pub fn count_drawn(&mut self, drawn: DrawCount) {
        self.overlay.count(drawn);
    }

    pub(crate) fn toggle_stats_overlay(&mut self) {
        self.overlay.toggle();
    }

    /// The display scale, and the part of the window in pixels that panels leave free.
    pub(crate) fn place_stats_overlay(&mut self, scale: f32, area: Option<egui::Rect>) {
        self.overlay.place(scale, area);
    }

    pub fn present(&mut self, frame: Frame) {
        let surface = stats_overlay::Surface {
            adapter: &self.adapter.name,
            backend: self.adapter.backend,
            size: (self.config.width, self.config.height),
            present_mode: self.config.present_mode,
        };
        self.overlay
            .paint(&self.device, &self.queue, &frame.texture.texture, surface);
        if std::mem::take(&mut self.capture_requested) {
            self.captured = Some(self.read_back(&frame.texture.texture));
        }
        self.presented += 1;
        self.queue.present(frame.texture);
        if frame.reconfigure_after {
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Copies `texture` into CPU memory, waiting for the GPU.
    fn read_back(&self, texture: &wgpu::Texture) -> Result<Picture, CaptureError> {
        let bgra = is_bgra(texture.format())?;
        let (width, height) = (texture.width(), texture.height());
        // Rows in a buffer start at multiples of 256 bytes.
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screenshot"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (send, receive) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                // The receiver outlives the poll below.
                let _ = send.send(result);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(CaptureError::Poll)?;
        receive
            .try_recv()
            .map_err(|_| CaptureError::NoAnswer)?
            .map_err(CaptureError::Map)?;
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(CaptureError::Range)?;
        let rgb = rgb_from_rows(&data, width, stride, bgra);
        drop(data);
        buffer.unmap();
        Ok(Picture { width, height, rgb })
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
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok((view, size))
    }
}

/// Whether the bytes of a pixel of `format` are blue, green, red, alpha (`false`: red,
/// green, blue, alpha).
fn is_bgra(format: wgpu::TextureFormat) -> Result<bool, CaptureError> {
    use wgpu::TextureFormat as F;
    match format {
        F::Bgra8Unorm | F::Bgra8UnormSrgb => Ok(true),
        F::Rgba8Unorm | F::Rgba8UnormSrgb => Ok(false),
        other => Err(CaptureError::Format(other)),
    }
}

/// The colours of four-byte pixels in rows of `stride` bytes, without alpha and padding.
fn rgb_from_rows(data: &[u8], width: u32, stride: u32, bgra: bool) -> Vec<u8> {
    let mut rgb = Vec::new();
    for row in data.chunks_exact(stride as usize) {
        for &[a, b, c, _] in &row.as_chunks::<4>().0[..width as usize] {
            rgb.extend_from_slice(&if bgra { [c, b, a] } else { [a, b, c] });
        }
    }
    rgb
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

/// Closes the validation error scope opened around the creation of `module` from `source` and
/// of its pipelines, turning a caught error into a one-line message.
pub fn check_shader(
    scope: wgpu::ErrorScopeGuard,
    module: &wgpu::ShaderModule,
    source: &ShaderSource,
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
            let place = m.location.map(|at| (at.line_number, at.line_position));
            (place, first.to_string())
        });
    let (place, summary) = detail.unwrap_or_else(|| (None, err.to_string()));
    // One line, so a broken file logs exactly one error line.
    let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
    Err(source.error(place, &summary))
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
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_and_alpha_are_dropped_and_bgra_is_turned_round() {
        // Two rows of one pixel, each padded to eight bytes.
        let data = [1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8, 0, 0, 0, 0];
        assert_eq!(rgb_from_rows(&data, 1, 8, false), [1, 2, 3, 5, 6, 7]);
        assert_eq!(rgb_from_rows(&data, 1, 8, true), [3, 2, 1, 7, 6, 5]);
    }
}
