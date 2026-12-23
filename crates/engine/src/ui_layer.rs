//! The plumbing of egui (spec section 3.12): window events in, one UI pass per frame,
//! and painting on top of the rendered scene. It knows nothing about what the UI shows.

use winit::event::WindowEvent;
use winit::window::Window;

use crate::gpu::Gpu;

pub struct UiLayer {
    context: egui::Context,
    state: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    /// Triangles of the last pass, to be painted over the frame.
    primitives: Vec<egui::ClippedPrimitive>,
    pixels_per_point: f32,
    /// Textures the last pass gave up; freed once its frame is behind us.
    to_free: Vec<egui::TextureId>,
}

impl UiLayer {
    /// `theme` sets up the look of the program's UI.
    pub fn new(window: &Window, gpu: &Gpu, theme: fn(&egui::Context)) -> Self {
        let context = egui::Context::default();
        theme(&context);
        let state = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.config.format,
            egui_wgpu::RendererOptions::default(),
        );
        Self {
            context,
            state,
            renderer,
            primitives: Vec::new(),
            pixels_per_point: 1.0,
            to_free: Vec::new(),
        }
    }

    /// Hands a window event to egui. Returns whether egui wants it for itself.
    pub(crate) fn on_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.state.on_window_event(window, event).consumed
    }

    /// Builds the UI of one frame. New textures are uploaded here, so that they are not
    /// lost if the frame cannot be drawn.
    pub fn run(&mut self, window: &Window, gpu: &Gpu, mut build: impl FnMut(&mut egui::Ui)) {
        for id in self.to_free.drain(..) {
            self.renderer.free_texture(&id);
        }
        let input = self.state.take_egui_input(window);
        let mut output = self.context.run_ui(input, |ui| build(ui));
        self.state
            .handle_platform_output(window, output.platform_output);
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.renderer
                    .update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        self.to_free
            .extend(output.textures_delta.free.iter().copied());
        output.textures_delta.clear();
        self.pixels_per_point = output.pixels_per_point;
        self.primitives = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
    }

    /// Records a pass that draws the UI over `view`, a frame of `size` pixels. The
    /// returned command buffers must be submitted before the encoder's.
    pub fn paint(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: (u32, u32),
    ) -> Vec<wgpu::CommandBuffer> {
        if self.primitives.is_empty() {
            return Vec::new();
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: self.pixels_per_point,
        };
        let buffers = self.renderer.update_buffers(
            &gpu.device,
            &gpu.queue,
            encoder,
            &self.primitives,
            &screen,
        );
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        self.renderer.render(&mut pass, &self.primitives, &screen);
        buffers
    }
}
