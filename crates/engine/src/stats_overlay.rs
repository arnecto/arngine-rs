//! The statistics that F3 shows over a corner of the picture: frame rate and times, what a
//! frame draws, the graphics adapter and the surface.
//!
//! `Gpu` owns it and paints it in `Gpu::present`, so every program on the engine's window has
//! it, whatever renders, with or without the editor or a UI of its own. It has its own egui
//! context. While it is hidden nothing is measured or painted. The text is laid out only when
//! it changes (about twice a second); the frames between paint the same triangles again.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::stats::DrawCount;

/// How long frames are counted before the numbers shown change.
const PERIOD: Duration = Duration::from_millis(500);
/// Distance from the edges of the free area, in points.
const MARGIN: f32 = 8.0;
/// Space between the text and the edge of its box, in points.
const PADDING: f32 = 6.0;
const FONT_SIZE: f32 = 12.0;

/// The numbers of one period.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    fps: f64,
    average_ms: f64,
    worst_ms: f64,
}

/// Frames counted since the shown numbers last changed.
#[derive(Clone, Copy, Debug, Default)]
struct Meter {
    time: Duration,
    worst: Duration,
    frames: u32,
}

impl Meter {
    /// Counts a frame that took `frame`; the numbers of the period once it is over.
    fn add(&mut self, frame: Duration) -> Option<Reading> {
        self.time += frame;
        self.worst = self.worst.max(frame);
        self.frames += 1;
        if self.time < PERIOD {
            return None;
        }
        let seconds = self.time.as_secs_f64();
        let reading = Reading {
            fps: f64::from(self.frames) / seconds,
            average_ms: seconds * 1000.0 / f64::from(self.frames),
            worst_ms: self.worst.as_secs_f64() * 1000.0,
        };
        *self = Self::default();
        Some(reading)
    }
}

/// What does not change while the program runs, and the surface.
#[derive(Clone, Copy)]
pub(crate) struct Surface<'a> {
    pub adapter: &'a str,
    pub backend: wgpu::Backend,
    pub size: (u32, u32),
    pub present_mode: wgpu::PresentMode,
}

pub(crate) fn backend_name(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Dx12 => "DX12",
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Gl => "GL",
        wgpu::Backend::Metal => "Metal",
        other => other.to_str(),
    }
}

/// Replaces `out` with the lines of the overlay. `drawn` is `None` if the renderer counts
/// nothing.
fn write_text(
    out: &mut String,
    reading: Option<Reading>,
    drawn: Option<DrawCount>,
    surface: Surface<'_>,
) {
    out.clear();
    // Writing to a `String` cannot fail.
    let _ = match reading {
        Some(r) => write!(
            out,
            "{:.0} fps\nframe {:.1} ms, worst {:.1} ms",
            r.fps, r.average_ms, r.worst_ms
        ),
        None => write!(out, "- fps\nframe - ms, worst - ms"),
    };
    let _ = match drawn {
        Some(d) => write!(out, "\n{} triangles, {} draw calls", d.triangles, d.draws),
        None => write!(out, "\n- triangles, - draw calls"),
    };
    let vsync = match surface.present_mode {
        wgpu::PresentMode::Immediate | wgpu::PresentMode::Mailbox => "off",
        _ => "on",
    };
    let _ = write!(
        out,
        "\n{}\n{}, {} x {}\n{:?}, vsync {vsync}",
        surface.adapter,
        backend_name(surface.backend),
        surface.size.0,
        surface.size.1,
        surface.present_mode,
    );
}

/// What the triangles on the screen were laid out for.
#[derive(Clone, Copy, PartialEq)]
struct Placement {
    size: (u32, u32),
    scale: f32,
    /// The part of the window that panels leave free, in pixels.
    area: Option<egui::Rect>,
}

/// What painting needs; made when the overlay is first shown.
struct Painter {
    context: egui::Context,
    renderer: egui_wgpu::Renderer,
    primitives: Vec<egui::ClippedPrimitive>,
    placement: Option<Placement>,
}

#[derive(Default)]
pub(crate) struct StatsOverlay {
    shown: bool,
    meter: Meter,
    reading: Option<Reading>,
    last_frame: Option<Instant>,
    /// Of the frame about to be presented.
    drawn: Option<DrawCount>,
    scale: f32,
    area: Option<egui::Rect>,
    text: String,
    painter: Option<Painter>,
}

impl StatsOverlay {
    pub(crate) fn toggle(&mut self) {
        self.shown = !self.shown;
        // Nothing of an earlier showing is left.
        self.meter = Meter::default();
        self.reading = None;
        self.last_frame = None;
        if let Some(painter) = &mut self.painter {
            painter.placement = None;
        }
    }

    pub(crate) fn count(&mut self, drawn: DrawCount) {
        self.drawn = Some(drawn);
    }

    /// The display scale and the free part of the window in pixels (`None`: all of it).
    pub(crate) fn place(&mut self, scale: f32, area: Option<egui::Rect>) {
        self.scale = scale;
        self.area = area;
    }

    /// Paints over `texture`, a frame that is about to be presented.
    pub(crate) fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        surface: Surface<'_>,
    ) {
        let drawn = self.drawn.take();
        if !self.shown {
            return;
        }
        let now = Instant::now();
        let reading = self
            .last_frame
            .replace(now)
            .and_then(|last| self.meter.add(now.duration_since(last)));
        let changed = reading.is_some();
        self.reading = reading.or(self.reading);
        let placement = Placement {
            size: (texture.width(), texture.height()),
            scale: if self.scale > 0.0 { self.scale } else { 1.0 },
            area: self.area,
        };
        let painter = self.painter.get_or_insert_with(|| Painter {
            context: egui::Context::default(),
            renderer: egui_wgpu::Renderer::new(
                device,
                texture.format(),
                egui_wgpu::RendererOptions::default(),
            ),
            primitives: Vec::new(),
            placement: None,
        });
        if changed || painter.placement != Some(placement) {
            write_text(&mut self.text, self.reading, drawn, surface);
            painter.lay_out(device, queue, &self.text, placement);
        }
        painter.draw(device, queue, texture, placement);
    }
}

impl Painter {
    /// Makes the triangles of `text` in the top right corner of the free area.
    fn lay_out(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        text: &str,
        placement: Placement,
    ) {
        let scale = placement.scale;
        let (width, height) = placement.size;
        let screen = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width as f32, height as f32) / scale,
        );
        let area = placement.area.map_or(screen, |area| {
            egui::Rect::from_min_max(
                (area.min.to_vec2() / scale).to_pos2(),
                (area.max.to_vec2() / scale).to_pos2(),
            )
        });
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            max_texture_side: Some(device.limits().max_texture_dimension_2d as usize),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let mut output = self.context.run_ui(input, |ui| {
            let painter = ui.painter();
            let galley = painter.layout_no_wrap(
                text.to_owned(),
                egui::FontId::monospace(FONT_SIZE),
                egui::Color32::WHITE,
            );
            let size = galley.size() + egui::Vec2::splat(2.0 * PADDING);
            let corner = egui::pos2(
                (area.right() - MARGIN - size.x).max(area.left()),
                area.top() + MARGIN,
            );
            // Dark enough for white text over a bright sky.
            painter.rect_filled(
                egui::Rect::from_min_size(corner, size),
                4.0,
                egui::Color32::from_black_alpha(190),
            );
            painter.galley(
                corner + egui::Vec2::splat(PADDING),
                galley,
                egui::Color32::WHITE,
            );
        });
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(device, queue, *id, delta);
            }
        }
        for id in &output.textures_delta.free {
            self.renderer.free_texture(id);
        }
        output.textures_delta.clear();
        self.primitives = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        self.placement = Some(placement);
    }

    /// Submits a pass that draws the triangles over `texture`.
    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        placement: Placement,
    ) {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [placement.size.0, placement.size.1],
            pixels_per_point: placement.scale,
        };
        let buffers =
            self.renderer
                .update_buffers(device, queue, &mut encoder, &self.primitives, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("statistics"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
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
        }
        queue.submit(buffers.into_iter().chain([encoder.finish()]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn surface(present_mode: wgpu::PresentMode) -> Surface<'static> {
        Surface {
            adapter: "Some GPU",
            backend: wgpu::Backend::Dx12,
            size: (1280, 720),
            present_mode,
        }
    }

    #[test]
    fn a_period_gives_rate_average_and_worst_and_starts_anew() {
        let mut meter = Meter::default();
        for _ in 0..23 {
            assert_eq!(meter.add(ms(20)), None);
        }
        let reading = meter.add(ms(40)).expect("half a second has passed");
        assert!((reading.fps - 48.0).abs() < 1e-9, "{}", reading.fps);
        assert!((reading.average_ms - 500.0 / 24.0).abs() < 1e-9);
        assert_eq!(reading.worst_ms, 40.0);
        let next = meter.add(ms(500)).expect("one long frame");
        assert_eq!(
            (next.fps, next.average_ms, next.worst_ms),
            (2.0, 500.0, 500.0)
        );
    }

    #[test]
    fn the_text_shows_every_number() {
        let reading = Reading {
            fps: 59.94,
            average_ms: 16.683,
            worst_ms: 33.36,
        };
        let drawn = DrawCount {
            draws: 7,
            triangles: 12345,
        };
        let mut text = String::from("old");
        let fifo = surface(wgpu::PresentMode::Fifo);
        write_text(&mut text, Some(reading), Some(drawn), fifo);
        assert_eq!(
            text,
            "60 fps\nframe 16.7 ms, worst 33.4 ms\n12345 triangles, 7 draw calls\n\
             Some GPU\nDX12, 1280 x 720\nFifo, vsync on"
        );
        write_text(&mut text, None, None, surface(wgpu::PresentMode::Immediate));
        assert!(text.starts_with("- fps\n"), "{text}");
        assert!(text.contains("- triangles"), "{text}");
        assert!(text.ends_with("Immediate, vsync off"), "{text}");
    }
}
