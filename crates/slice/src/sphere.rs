//! The sphere demo as a program of the engine's window.

use std::path::PathBuf;
use std::sync::Arc;

use engine::gpu::{Gpu, RenderOptions};
use engine::window::Program;
use winit::window::Window;

use crate::renderer::Renderer;
use crate::sim::Simulation;

pub struct SphereDemo {
    sim: Simulation,
    /// Created once the window exists.
    renderer: Option<Renderer>,
}

impl SphereDemo {
    pub fn new(sim: Simulation) -> Self {
        Self {
            sim,
            renderer: None,
        }
    }

    fn renderer_mut(&mut self) -> Result<&mut Renderer, String> {
        self.renderer
            .as_mut()
            .ok_or_else(|| "there is no renderer yet".to_string())
    }
}

impl Program for SphereDemo {
    fn shader_name(&self) -> &'static str {
        "mesh.wgsl"
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
    ) -> Result<(), String> {
        let capacity = self.sim.entity_count() as usize;
        self.renderer = Some(Renderer::new(window, options, capacity, assets_dir)?);
        Ok(())
    }

    fn step(&mut self) {
        self.sim.step();
    }

    fn render(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            renderer.render(&self.sim);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(width, height);
        }
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        self.renderer.as_mut().map(Renderer::gpu_mut)
    }

    fn ready(&self) -> bool {
        self.renderer.as_ref().is_some_and(Renderer::ready)
    }

    fn reload_shader(&mut self) -> Result<(), String> {
        self.renderer_mut()?.reload_shader()
    }

    fn reload_mesh(&mut self) -> Result<Option<String>, String> {
        self.renderer_mut()?.reload_mesh()
    }

    fn reload_texture(&mut self) -> Result<bool, String> {
        self.renderer_mut()?.reload_texture()
    }
}
