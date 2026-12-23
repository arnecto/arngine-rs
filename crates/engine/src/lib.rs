//! Engine library: the window and the programs it runs, input, GPU setup, assets, audio,
//! cameras, the world and its fixed step, the scene renderer, levels and the editor.
//!
//! - `module` is what authors of modules and programs get: `crates/cars` and
//!   `crates/slice` use nothing else. It shows types of rapier, wgpu, winit and egui.
//! - The root of the crate stays empty. It is kept for what games get, which shows none of
//!   those types (`docs/PLAN_ENGINE_SPLIT.md`, step 8).
//! - Everything else is internal. An item is `pub` only if `module` lists it (or its type);
//!   the lint below reports the others.

#![warn(unreachable_pub)]

mod app;
mod assets;
mod audio;
mod base;
mod bmp;
#[cfg(test)]
mod boundary;
#[cfg(feature = "editor")]
mod editor;
#[cfg(feature = "editor")]
mod editor_settings;
#[cfg(feature = "editor")]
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
