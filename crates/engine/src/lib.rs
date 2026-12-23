//! Engine library: window and the programs it runs, input, GPU setup, assets, audio,
//! cameras, the world and its fixed step, the scene renderer, levels and the editor.
//!
//! What other crates can use of the engine is in `module`.
mod app;
mod assets;
mod audio;
mod base;
mod bmp;
#[cfg(test)]
mod boundary;
mod editor;
mod editor_settings;
mod editor_ui;
mod fly_camera;
mod follow_camera;
mod gpu;
mod hash;
mod hot_reload;
mod input;
mod level;
pub mod module;
mod object;
mod obstacle;
mod orbit_camera;
mod placement;
mod profile;
mod random;
mod render;
mod shader;
mod shadow;
mod stats;
mod sun;
mod texture;
mod time;
mod ui_layer;
mod window;
mod world;
mod zone;
