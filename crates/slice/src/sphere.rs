//! The sphere demo as a program of the engine's window. It has no keys and no UI.

use std::path::PathBuf;
use std::sync::Arc;

use engine::module::app::App;
use engine::module::gpu::{Gpu, RenderOptions};
use engine::module::hot_reload::WatchList;
use engine::module::input::Input;
use engine::module::ui_layer::UiLayer;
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

impl App for SphereDemo {
    fn watch_list(&self) -> WatchList {
        WatchList {
            shaders: vec!["mesh.wgsl"],
            files: Vec::new(),
        }
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        _measure: bool,
    ) -> Result<(), String> {
        let capacity = self.sim.entity_count() as usize;
        self.renderer = Some(Renderer::new(window, options, capacity, assets_dir)?);
        Ok(())
    }

    fn step(&mut self, _input: &Input) {
        self.sim.step();
    }

    fn render(&mut self, _ui: Option<&mut UiLayer>) {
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

    fn reload_mesh(&mut self) -> Option<Result<Option<String>, String>> {
        Some(self.renderer_mut().and_then(Renderer::reload_mesh))
    }

    fn reload_texture(&mut self) -> Option<Result<bool, String>> {
        Some(self.renderer_mut().and_then(Renderer::reload_texture))
    }
}
